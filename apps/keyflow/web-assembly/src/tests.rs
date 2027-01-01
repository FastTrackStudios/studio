//! The made-up charts read, and each has a document that undoes.

use project::{HistoryAction, Project as _, ProjectAction};

mod pitches;

#[test]
fn every_made_up_chart_reads_and_has_its_document() {
    let library = super::made_up();
    assert_eq!(library.len(), library_bundle::MADE_UP.len());
    for entry in &library {
        assert!(entry.opened().page().is_ok_and(|page| !page.sections.is_empty()), "{}", entry.title);
        let live = super::live::live(entry, keyflow_pages::live::Start::Kept).expect("its document");
        let undone = live.project.execute(ProjectAction::History(HistoryAction::Undo));
        assert!(undone.is_err(), "{}: opening isn't a step to undo", entry.title);
    }
}

#[test]
fn the_app_is_at_editor_and_a_sign_in_keeps_its_own_address() {
    use super::place::named;
    for old in ["/", "/index.html", "/home", "/home/", "/editor/"] {
        assert_eq!(named(old), Some("/editor"), "{old}");
    }
    for stays in ["/editor", "/auth/callback", "/s/band/token"] {
        assert_eq!(named(stays), None, "{stays}");
    }
}

mod account {
    use drive_access::{DocPath, OrgId};
    use drive_access_fake::{FakeDrive, Network};
    use keyflow_drive::Account;
    use keyflow_pages::state::Entry;
    use project::Project as _;
    use std::cell::{Cell, RefCell};
    use std::future::Future as _;
    use std::rc::Rc;

    use dioxus::prelude::*;
    use keyflow_pages::chart::OpenChart;
    use keyflow_pages::state::Keyflow;
    use keyflow_pages::supply::{Banner, Saving};

    use kept_drive_access::memory::Memory;

    use keyflow_live_assembly::Together;
    use web_drive_access::{Heard, Met};

    use super::super::library::{Keeper, Unsaved};
    use super::super::rooms::{Place, Rooms, Say};
    use super::super::unwritten::Unwritten;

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

    fn unwritten(device: &Memory) -> Unwritten<Memory> {
        Unwritten::new(device.clone(), &org(), Some("someone"))
    }

    fn banner() -> Banner {
        Banner {
            text: "Your songs".to_owned(),
            offer: None,
        }
    }

    #[test]
    fn home_lists_the_songs_unread_and_opening_one_reads_it() {
        let (_drive, account, entries) = account();
        assert_eq!(
            entries.iter().map(|entry| entry.title.as_str()).collect::<Vec<_>>(),
            ["Anchor", "Harbor Lights"]
        );
        assert!(
            entries
                .iter()
                .all(|entry| entry.unread && entry.text.is_empty() && entry.song.is_none()),
            "listed, not read"
        );
        let supply = super::super::library::supply(&account, &Unsaved::default(), banner());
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
        let reader = super::super::library::supply(&account, &Unsaved::default(), banner())
            .read
            .expect("a reader");
        let why = pollster::block_on((reader.0)(broken)).expect_err("it doesn't read");
        assert!(why.contains("doesn't read as a song"), "{why}");
    }

    #[test]
    fn a_new_chart_is_the_next_free_name_among_the_library_and_a_song() {
        let (_drive, account, mut library) = account();
        let supply = super::super::library::supply(&account, &Unsaved::default(), banner());
        let place = supply.place.expect("it says where a new chart goes");
        let first = (place.0)(&library, "Untitled").expect("placed");
        assert_eq!(
            (first.title.as_str(), first.from.as_str()),
            ("Untitled", "Studio/Songs/Untitled/Untitled.session")
        );
        let song = first.song.as_ref().expect("a song, never `.kf` text alone");
        assert!(
            session_text::to_text(song).contains("chart-sections"),
            "the chart is the typed document"
        );
        assert!(first.text.starts_with("#C 120bpm 4/4\n"), "nobody has named it: {}", first.text);
        library.push(first);
        let second = (place.0)(&library, "Untitled").expect("placed");
        assert_eq!(second.title, "Untitled 2", "a name taken gets a number");
    }

    #[test]
    fn a_chart_filed_before_it_was_named_says_its_title_and_one_never_named_has_none() {
        let (_drive, account, library) = account();
        let place = super::super::library::supply(&account, &Unsaved::default(), banner())
            .place
            .expect("it says where a new chart goes");
        let entry = (place.0)(&library, "Untitled").expect("placed");
        let path = DocPath::new(&entry.from).expect("a path");
        let mut chart = entry.opened();
        let write = |chart: &keyflow_pages::chart::OpenChart| {
            let song = *chart.song.clone().expect("a song");
            pollster::block_on(account.write(&path, song, &mut |_, _| None)).expect("written");
        };
        let set = |chart: &mut keyflow_pages::chart::OpenChart, action| chart.apply(&action).expect("applied");
        set(
            &mut chart,
            chart::ChartAction::SetChord {
                bar: 1,
                beat: 1,
                chord: "G".into(),
            },
        );
        assert!(chart.text.starts_with("#C 120bpm 4/4\n"), "{}", chart.text);
        write(&chart);
        assert_eq!(pollster::block_on(account.title(&path)), None);
        set(
            &mut chart,
            chart::ChartAction::SetHeader {
                field: chart::HeaderField::Title,
                value: "Quiet Harbor".into(),
            },
        );
        write(&chart);
        assert_eq!(
            pollster::block_on(account.title(&path)).as_deref(),
            Some("Quiet Harbor"),
            "{}",
            chart.text
        );
    }

    const FIXTURES: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../features/music/chord-charts/keyflow-import/fixtures/"
    );

    /// `file` of the import fixtures, as bytes, read the way the page reads it.
    fn brought(name: &str) -> keyflow_pages::supply::Brought {
        let bytes = std::fs::read(format!("{FIXTURES}{name}")).expect("the fixture");
        let imported = keyflow_import::import(name, &bytes).unwrap_or_else(|why| panic!("{name}: {why}"));
        keyflow_pages::supply::Brought {
            title: imported.title,
            text: imported.text,
        }
    }

    #[test]
    fn each_format_taken_is_a_song_of_its_own_and_a_name_taken_gets_a_number() {
        let (_drive, account, library) = account();
        let take = super::super::library::supply(&account, &Unsaved::default(), banner())
            .take
            .expect("it keeps imports");
        let mut library = library;
        for name in [
            "lantern-road.cho",
            "paper-lanterns.musicxml",
            "paper-lanterns.mxl",
            "lantern-street.html",
            "paper-harbor.txt",
        ] {
            let taken = (take.0)(&library, &brought(name)).unwrap_or_else(|why| panic!("{name}: {why}"));
            let at = &taken.entry.from;
            assert!(at.starts_with("Studio/Songs/") && at.ends_with(".session"), "{name}: {at}");
            assert!(taken.entry.song.is_some() && !taken.entry.unread, "{name}: a song, kept");
            assert!(
                taken.entry.opened().page().is_ok_and(|page| !page.sections.is_empty()),
                "{name}: it engraves"
            );
            library.push(taken.entry);
        }
        let titles: Vec<_> = library.iter().map(|entry| entry.title.as_str()).collect();
        assert!(
            titles.iter().filter(|title| title.starts_with("Paper Lanterns")).count() == 2,
            "the same title twice: {titles:?}"
        );
        let mut at: Vec<_> = library.iter().map(|entry| entry.from.clone()).collect();
        at.sort();
        at.dedup();
        assert_eq!(at.len(), library.len(), "no song written over another: {titles:?}");
    }

    #[test]
    fn a_kf_file_taken_is_unchanged_on_the_page() {
        let (_drive, account, library) = account();
        let take = super::super::library::supply(&account, &Unsaved::default(), banner())
            .take
            .expect("it keeps imports");
        let kf = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../features/music/keyflow/keyflow-lang/fixtures/charts/"
        );
        for name in ["harbor-lights", "paper-boats", "steady-ground", "two-roads"] {
            let bytes = std::fs::read(format!("{kf}{name}.kf")).expect("the fixture");
            let imported = keyflow_import::import(&format!("{name}.kf"), &bytes).expect("it reads");
            let taken = (take.0)(
                &library,
                &keyflow_pages::supply::Brought {
                    title: imported.title,
                    text: imported.text,
                },
            )
            .expect("kept");
            assert!(taken.lost.is_empty(), "{name}: {:?}", taken.lost);
        }
    }

    #[test]
    fn a_song_taken_is_on_drive_and_listed_again() {
        let (drive, account, library) = account();
        let take = super::super::library::supply(&account, &Unsaved::default(), banner())
            .take
            .expect("it keeps imports");
        let taken = (take.0)(&library, &brought("lantern-road.cho")).expect("kept");
        drive.put(
            &org(),
            &DocPath::new(&taken.entry.from).unwrap(),
            session_text::to_text(taken.entry.song.as_ref().unwrap()),
        );
        let listed = pollster::block_on(account.songs(|_| {})).expect("listed");
        let entries = super::super::library::entries(&listed);
        assert!(
            entries.iter().any(|entry| entry.from == taken.entry.from),
            "listed after a reload: {:?}",
            entries.iter().map(|e| &e.from).collect::<Vec<_>>()
        );
        let read = read(
            &account,
            &Unsaved::default(),
            entries.iter().find(|entry| entry.from == taken.entry.from).unwrap(),
        );
        assert_eq!(read.text, taken.entry.text);
    }

    const HARBOR: &str = "Studio/Songs/Harbor Lights/Harbor Lights.session";
    const ANCHOR: &str = "Studio/Songs/Anchor/Anchor.session";

    /// `body` with a window's state in hand, as the page has it.
    fn in_a_window(library: Vec<Entry>, body: impl FnOnce(Keyflow) + 'static) {
        window(library, body);
    }

    /// As [`in_a_window`], and the window, still open.
    fn window(library: Vec<Entry>, body: impl FnOnce(Keyflow) + 'static) -> VirtualDom {
        type Body = Rc<Cell<Option<Box<dyn FnOnce(Keyflow)>>>>;
        #[derive(Clone)]
        struct Given(Vec<Entry>, Body, Rc<Cell<bool>>);
        fn root(given: Given) -> Element {
            use_hook(|| {
                let opener = keyflow_pages::state::Opener(Rc::new(super::super::live::live));
                let keyflow = Keyflow::new(given.0.clone(), None, None, None, Some(opener), None);
                (given.1.take().expect("run once"))(keyflow);
                given.2.set(true);
            });
            rsx! {}
        }
        let done = Rc::new(Cell::new(false));
        let body: Body = Rc::new(Cell::new(Some(Box::new(body))));
        let mut dom = VirtualDom::new_with_props(root, Given(library, body, done.clone()));
        dom.rebuild_in_place();
        assert!(done.get(), "it ran to its end");
        dom
    }

    /// Home says what the browser answered, after what it said before, and
    /// offers the copy once.
    #[test]
    fn home_says_whether_the_browser_will_keep_what_was_made_here_and_offers_a_copy() {
        use super::super::own::{How, OpenSets, Own};
        in_a_window(Vec::new(), |keyflow| {
            let device = Memory::default();
            let here = super::super::here::Here::new(device.clone());
            let refuses = Rc::new(|| -> std::pin::Pin<Box<dyn Future<Output = bool>>> { Box::pin(std::future::ready(false)) });
            let own = Own::new(here, device.clone(), OpenSets::default(), device, refuses, false);
            assert_eq!(pollster::block_on(own.how()), How::ForNow);
            let (_drive, account, _) = account();
            let mut supply = keyflow.supply;
            supply.set(Some(super::super::library::supply(&account, &Unsaved::default(), banner())));
            for (how, words) in [
                (How::ForNow, "which may clear it"),
                (How::Lasts, "kept in this browser only"),
                (How::Nothing, "keeps nothing"),
            ] {
                own.tell(keyflow, "Before.", how);
                let supply = keyflow.supply.peek().clone().unwrap();
                let said = supply.banner.unwrap().text;
                assert!(said.starts_with("Before. ") && said.contains(words), "{said}");
                let offered: Vec<_> = supply.also.iter().map(|also| also.label.as_str()).collect();
                assert_eq!(offered, ["Save a copy"]);
            }
        });
    }

    /// `text` typed over the chart shown, its own undo step.
    fn types(keyflow: Keyflow, text: &str) {
        let mut editor = keyflow.editor;
        editor.set(chord_chart_view::view::editor_state::EditorState::new(text.to_owned()));
        keyflow.flush_typed();
        keyflow.stop_typing();
    }

    #[test]
    fn a_new_chart_is_one_document_from_the_first_press_named_and_kept() {
        use keyflow_pages::actions::Action;
        let (_drive, account, entries) = account();
        in_a_window(Vec::new(), move |keyflow| {
            let supply = super::super::library::supply(&account, &Unsaved::default(), banner());
            let (mut supplied, mut library) = (keyflow.supply, keyflow.library);
            supplied.set(Some(supply));
            library.set(entries);
            keyflow.run(Action::NewChart);
            let document = keyflow.live.peek().clone().expect("before anything is entered");
            assert_eq!(keyflow.document_note(), None);
            let began = keyflow.chart.peek().text.clone();
            let named = format!("Paper Boats\n{began}");
            types(keyflow, &named);
            keyflow.run(Action::Undo);
            assert_eq!((keyflow.said.peek().clone(), keyflow.chart.peek().text.clone()), (None, began));
            keyflow.run(Action::Redo);
            assert_eq!(keyflow.chart.peek().text, named);
            // Kept on Drive under another name: the same document still.
            let from = keyflow.chart.peek().from.clone();
            keyflow.moved(&from, "Studio/Songs/Paper Boats 2/Paper Boats 2.session");
            keyflow.run(Action::Undo);
            assert_eq!(keyflow.said.peek().clone(), None);
            assert!(keyflow.live.peek().as_ref() == Some(&document), "never another");
        });
    }

    fn read(account: &Account<FakeDrive>, unsaved: &Unsaved, entry: &Entry) -> Entry {
        let reader = super::super::library::supply(account, unsaved, banner()).read.expect("a reader");
        pollster::block_on((reader.0)(entry)).expect("it reads")
    }

    /// `entry`'s chart with its first bar's chord changed.
    fn edited(entry: &Entry, symbol: &str) -> OpenChart {
        let mut chart = entry.opened();
        chart
            .apply(&chart::ChartAction::SetChord {
                bar: 1,
                beat: 1,
                chord: symbol.to_owned(),
            })
            .expect("the chart takes it");
        chart
    }

    fn stored(drive: &FakeDrive, at: &str) -> project::ProjectState {
        use drive_access::DriveAccess as _;
        let bytes = pollster::block_on(drive.read(&org(), &DocPath::new(at).unwrap())).expect("it's there");
        session_text::from_text(&String::from_utf8(bytes).unwrap()).expect("it reads")
    }

    fn text_of(song: &project::ProjectState) -> String {
        session_chart::text_of(song, &session_chart::open(song).expect("a chart"))
    }

    fn with_a_track(song: &project::ProjectState) -> project::ProjectState {
        song.apply_all(&[project::ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(7), "Keys"),
        })])
        .expect("a track")
    }

    #[test]
    fn a_song_opened_again_before_its_change_is_written_opens_with_the_change() {
        let (_drive, account, entries) = account();
        let unsaved = Unsaved::default();
        let chart = edited(&read(&account, &unsaved, &entries[1]), "Am");
        unsaved.changed(HARBOR, chart.clone());
        assert_eq!(read(&account, &unsaved, &entries[1]).text, chart.text);
    }

    #[test]
    fn two_songs_changed_one_after_the_other_are_both_kept() {
        let (drive, account, entries) = account();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&Memory::default()), None);
            let (anchor, harbor) = (
                edited(&read(&account, &unsaved, &entries[0]), "Am"),
                edited(&read(&account, &unsaved, &entries[1]), "Dm"),
            );
            unsaved.changed(ANCHOR, anchor.clone());
            unsaved.changed(HARBOR, harbor.clone());
            pollster::block_on(keeper.flush());
            assert_eq!(text_of(&stored(&drive, ANCHOR)), anchor.text);
            assert_eq!(text_of(&stored(&drive, HARBOR)), harbor.text);
            assert_eq!(*keyflow.saving.peek(), Saving::Saved);
        });
    }

    /// Drive's `/sync` in memory: who is in the one document there, and what
    /// they said that the others have yet to hear.
    #[derive(Clone, Default)]
    struct Meeting(Rc<RefCell<Vec<Pages>>>, Rc<RefCell<Vec<(u64, String)>>>);
    type Pages = (String, u64, Box<dyn FnMut(Met)>);
    /// A page with the song open.
    type Page = (Rooms, Together, Place, Unsaved, Rc<Keeper<FakeDrive, Memory>>, Entry);

    impl Meeting {
        fn rooms(&self, account: &Account<FakeDrive>, page: u64) -> Rooms {
            let meeting = self.clone();
            let meets = move |doc: &str, mut met: Box<dyn FnMut(Met)>| -> Say {
                met(Met::There);
                meeting.0.borrow_mut().push((doc.to_owned(), page, met));
                let said = meeting.1.clone();
                Box::new(move |json| said.borrow_mut().push((page, json)))
            };
            Rooms::met(Rc::new(meets), org(), "someone@example.com", account.clone())
        }

        fn carry(&self) {
            for (from, json) in self.1.take() {
                let mut pages = self.0.borrow_mut();
                let doc = pages.iter().find(|(_, page, _)| *page == from).expect("it's in").0.clone();
                for (_, _, met) in pages.iter_mut().filter(|(at, page, _)| *at == doc && *page != from) {
                    met(Met::Heard(Heard {
                        peer: from,
                        json: Some(json.clone()),
                    }));
                }
            }
        }
    }

    #[test]
    fn a_song_open_in_two_pages_is_edited_in_both_and_written_by_one() {
        two_pages(None);
    }

    /// As the one who wrote it goes, the version the other opened is put back elsewhere.
    #[test]
    fn a_version_put_back_as_the_writer_leaves_is_kept_by_the_next() {
        two_pages(Some(3));
    }

    /// The same, and the next one changes a bar that putting it back changed too.
    #[test]
    fn a_version_put_back_and_an_edit_of_the_same_bar_are_both_kept() {
        two_pages(Some(1));
    }

    /// `put_back`: whether it is, and the bar edited after.
    fn two_pages(put_back: Option<u32>) {
        let (drive, _, entries) = account();
        let meeting = Meeting::default();
        let first = stored(&drive, HARBOR);
        in_a_window(entries.clone(), move |keyflow| {
            let mut now = 1_000.0;
            let mut pages: Vec<_> = [1, 2]
                .map(|page| {
                    let account = Account::new(drive.clone(), org());
                    let rooms = meeting.rooms(&account, page);
                    let unsaved = Unsaved::default();
                    let entry = read(&account, &unsaved, &entries[1]);
                    let (together, _) = rooms.opened(&entry, now).expect("it's shared");
                    let keeper = Keeper::new(
                        account,
                        keyflow,
                        unsaved.clone(),
                        unwritten(&Memory::default()),
                        Some(rooms.clone()),
                    );
                    (rooms, together, Place::default(), unsaved, keeper, entry)
                })
                .into();
            let mut turns = |pages: &mut Vec<Page>, ms: u32| {
                for _ in 0..ms / 40 {
                    now += 40.0;
                    for (rooms, together, place, ..) in pages.iter_mut() {
                        rooms.turn(together, HARBOR, place, now);
                    }
                    meeting.carry();
                }
            };
            let chord = |together: &Together, bar: u32, chord: &str| {
                let song = together.room().song();
                let edit = chart::ChartAction::SetChord {
                    bar,
                    beat: 1,
                    chord: chord.to_owned(),
                };
                song.execute_all(session_chart::edit(&song.state(), &edit).expect("the chart takes it"))
                    .expect("the song takes it");
            };
            let written_or_copied = |page: &Page| {
                let (_, together, _, unsaved, keeper, entry) = page;
                let mut chart = entry.opened();
                chart.song = Some(Box::new(together.room().song().state()));
                unsaved.changed(HARBOR, chart);
                pollster::block_on(keeper.flush());
            };
            let written = |page: &Page| {
                written_or_copied(page);
                assert_eq!(*keyflow.saving.peek(), Saving::Saved);
            };
            turns(&mut pages, 3_000);
            chord(&pages[0].1, 1, "Am");
            chord(&pages[1].1, 2, "Bb");
            turns(&mut pages, 400);
            assert_eq!(
                session_text::to_text(&pages[0].1.room().song().state()),
                session_text::to_text(&pages[1].1.room().song().state())
            );
            let writers = pages.iter().filter(|page| page.1.room().keeps()).count();
            assert_eq!(writers, 1, "one writes the file");
            // Heard by whoever writes, and said so.
            turns(&mut pages, 2_500);
            // Whoever writes the file first: it isn't saved for the other until then.
            pages.sort_by_key(|page| !page.1.room().keeps());
            written(&pages[0]);
            assert!(!pages[1].1.room().is_handed_over(), "not told yet that it's written");
            turns(&mut pages, 200);
            written(&pages[1]);
            let text = text_of(&stored(&drive, HARBOR));
            assert!(text.contains("Am") && text.contains("Bb"), "{text}");
            // Said before it was written, so it's on its way however soon the writer goes.
            turns(&mut pages, 40);
            // Whoever wrote it closes: the other writes from now on, and nothing is a copy.
            let writer = pages.iter().position(|page| page.1.room().keeps()).expect("a writer");
            drop(pages.remove(writer));
            if put_back.is_some() {
                drive.put(&org(), &DocPath::new(HARBOR).unwrap(), session_text::to_text(&first));
            }
            turns(&mut pages, 9_000);
            chord(&pages[0].1, put_back.unwrap_or(1), "Dm");
            pages.iter().for_each(&written_or_copied);
            let text = text_of(&stored(&drive, HARBOR));
            let songs = pollster::block_on(Account::new(drive.clone(), org()).songs(|_| {})).expect("listed");
            if put_back == Some(1) {
                assert_eq!(text, text_of(&first), "what was put back stays");
                assert_eq!(songs.len(), entries.len() + 1, "the page's is a song of its own");
                return;
            }
            assert!(
                text.contains("Dm") && text.contains("Bb") != put_back.is_some() && !text.contains("Am"),
                "{text}"
            );
            assert_eq!(songs.len(), entries.len(), "no copy was made");
        });
    }

    /// The room wrote the song twice; elsewhere the version before is put back.
    #[test]
    fn a_version_put_back_elsewhere_is_kept_by_the_next_edit() {
        let (drive, account, entries) = account();
        let meeting = Meeting::default();
        in_a_window(entries.clone(), move |keyflow| {
            let rooms = meeting.rooms(&account, 1);
            let unsaved = Unsaved::default();
            let entry = read(&account, &unsaved, &entries[1]);
            let (together, _) = rooms.opened(&entry, 1_000.0).expect("it's shared");
            let keeper = Keeper::new(
                account,
                keyflow,
                unsaved.clone(),
                unwritten(&Memory::default()),
                Some(rooms.clone()),
            );
            let (mut place, mut now) = (Place::default(), 1_000.0);
            for _ in 0..75 {
                now += 40.0;
                rooms.turn(&together, HARBOR, &mut place, now);
            }
            let writes = |bar: u32, chord: &str| {
                let song = together.room().song();
                let edit = chart::ChartAction::SetChord {
                    bar,
                    beat: 1,
                    chord: chord.to_owned(),
                };
                song.execute_all(session_chart::edit(&song.state(), &edit).expect("the chart takes it"))
                    .expect("the song takes it");
                let mut chart = entry.opened();
                chart.song = Some(Box::new(song.state()));
                unsaved.changed(HARBOR, chart);
                pollster::block_on(keeper.flush());
                stored(&drive, HARBOR)
            };
            let first = writes(1, "Am");
            assert!(text_of(&writes(2, "Bb")).contains("Bb"));
            drive.put(&org(), &DocPath::new(HARBOR).unwrap(), session_text::to_text(&first));
            let text = text_of(&writes(1, "Dm"));
            assert!(text.contains("Dm") && !text.contains("Bb"), "{text}");
            let here = text_of(&together.room().song().state());
            assert_eq!(here, text, "the page shows what is kept");
        });
    }

    /// Two pages have the song open and nobody touches it; Session writes its file.
    #[test]
    fn a_song_changed_elsewhere_is_shown_on_every_page_that_has_it_open() {
        use futures_util::FutureExt as _;
        let (drive, account, entries) = account();
        let mut theirs = read(&account, &Unsaved::default(), &entries[1]).opened();
        theirs
            .apply(&chart::ChartAction::SetChord {
                bar: 1,
                beat: 1,
                chord: "Bbm".to_owned(),
            })
            .expect("the chart takes it");
        let theirs = session_text::to_text(theirs.song.as_deref().expect("a song"));
        let meeting = Meeting::default();
        type Pages = Rc<RefCell<Vec<(Rooms, Together, Place)>>>;
        let pages = Pages::default();
        let turns = |pages: &Pages, meeting: &Meeting, from: u32, to: u32| {
            for ms in (from..to).step_by(40) {
                for (rooms, together, place) in pages.borrow_mut().iter_mut() {
                    rooms.turn(together, HARBOR, place, f64::from(ms));
                }
                meeting.carry();
            }
        };
        let (opened, met) = (pages.clone(), meeting.clone());
        let mut dom = window(entries.clone(), move |_| {
            for page in [1, 2] {
                let account = Account::new(drive.clone(), org());
                let rooms = met.rooms(&account, page);
                let entry = read(&account, &Unsaved::default(), &entries[1]);
                let (together, _) = rooms.opened(&entry, 1_000.0).expect("it's shared");
                opened.borrow_mut().push((rooms, together, Place::default()));
            }
            turns(&opened, &met, 1_000, 5_000);
            drive.put(&org(), &DocPath::new(HARBOR).unwrap(), theirs);
            turns(&opened, &met, 5_000, 8_000);
        });
        // The file is read.
        let _ = dom.wait_for_work().now_or_never();
        turns(&pages, &meeting, 8_000, 10_000);
        for (_, together, _) in pages.borrow().iter() {
            let text = text_of(&together.room().song().state());
            assert_eq!(text.matches("Bbm").count(), 1, "{text}");
        }
    }

    /// An edit of Harbor Lights made with no network, by a page then closed.
    fn left_unwritten(drive: &FakeDrive, account: &Account<FakeDrive>, entries: &[Entry], device: &Memory) -> OpenChart {
        let chart = edited(&read(account, &Unsaved::default(), &entries[1]), "Am");
        drive.network(Network::Down);
        let (account, library, device, left) = (account.clone(), entries.to_vec(), device.clone(), chart.clone());
        in_a_window(library, move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account, keyflow, unsaved.clone(), unwritten(&device), None);
            unsaved.changed(HARBOR, left);
            pollster::block_on(keeper.flush());
            assert_eq!(
                *keyflow.saving.peek(),
                Saving::Waiting("No connection. Kept on this device until there is one".to_owned())
            );
        });
        chart
    }

    #[test]
    fn with_no_connection_and_no_room_on_the_device_it_says_the_change_isnt_kept() {
        let (drive, account, entries) = account();
        let chart = edited(&read(&account, &Unsaved::default(), &entries[1]), "Am");
        drive.network(Network::Down);
        let device = Memory::default();
        device.full.set(true);
        in_a_window(entries, move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account, keyflow, unsaved.clone(), unwritten(&device), None);
            unsaved.changed(HARBOR, chart);
            pollster::block_on(keeper.flush());
            assert!(
                matches!(&*keyflow.saving.peek(), Saving::Failed(why) if why.contains("no room on this device")),
                "{:?}",
                keyflow.saving.peek()
            );
        });
    }

    #[test]
    fn a_change_a_closed_page_couldnt_write_is_written_by_the_next() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        let chart = left_unwritten(&drive, &account, &entries, &device);
        // The next page: another account object, holding nothing; theirs has a track meanwhile.
        drive.network(Network::Up);
        drive.put(
            &org(),
            &DocPath::new(HARBOR).unwrap(),
            session_text::to_text(&with_a_track(&stored(&drive, HARBOR))),
        );
        let next = Account::new(drive.clone(), org());
        let resumed = pollster::block_on(unwritten(&device).resume(&next));
        assert_eq!(
            resumed
                .iter()
                .map(|chart| (chart.from.as_str(), chart.text.as_str()))
                .collect::<Vec<_>>(),
            [(HARBOR, chart.text.as_str())]
        );
        let written = device.clone();
        in_a_window(entries, move |keyflow| {
            let unsaved = Unsaved::default();
            for chart in resumed {
                unsaved.changed(&chart.from.clone(), chart);
            }
            let keeper = Keeper::new(next, keyflow, unsaved, unwritten(&written), None);
            pollster::block_on(keeper.flush());
        });
        let kept = stored(&drive, HARBOR);
        let both = with_a_track(chart.song.as_ref().unwrap());
        assert_eq!((text_of(&kept), kept.tracks.len()), (chart.text, both.tracks.len()), "both changes");
        let after = Account::new(drive, org());
        assert!(
            pollster::block_on(unwritten(&device).resume(&after)).is_empty(),
            "nothing is left to write"
        );
    }

    #[test]
    fn a_change_made_as_the_sign_in_runs_out_waits_on_the_device_and_is_written_after() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&device), None);
            let chart = edited(&read(&account, &unsaved, &entries[1]), "Am");
            unsaved.changed(HARBOR, chart.clone());
            drive.network(Network::SignedOut);
            pollster::block_on(keeper.flush());
            let said = keyflow.saving.peek().clone();
            assert!(
                matches!(&said, Saving::Waiting(why) if why.contains("Kept on this device") && why.contains("sign in")),
                "{said:?}"
            );
            assert_eq!(put_away(&drive, &device), [(HARBOR.to_owned(), chart.text.clone())]);
            drive.network(Network::Up);
            pollster::block_on(keeper.flush());
            assert_eq!(
                text_of(&stored(&drive, HARBOR)),
                chart.text,
                "signed in again: written, by the same page"
            );
        });
    }

    #[test]
    fn a_device_with_no_room_is_not_said_to_have_kept_a_change() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        device.full.set(true);
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&device), None);
            unsaved.changed(HARBOR, edited(&read(&account, &unsaved, &entries[1]), "Am"));
            drive.network(Network::Down);
            pollster::block_on(keeper.flush());
            let said = keyflow.saving.peek().clone();
            assert!(
                matches!(&said, Saving::Failed(why) if why.contains("leave this page open")),
                "{said:?}"
            );
        });
    }

    #[test]
    fn two_open_pages_each_keep_their_own_unwritten_change_to_a_song() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        let song = read(&account, &Unsaved::default(), &entries[1]);
        let (one, two) = (unwritten(&device), unwritten(&device));
        let (am, bm) = (edited(&song, "Am"), edited(&song, "Bm"));
        assert!(pollster::block_on(one.put(&account, HARBOR, &am)));
        assert!(pollster::block_on(two.put(&account, HARBOR, &bm)));
        // The first page writes its own: the second's still waits.
        pollster::block_on(one.done(HARBOR));
        assert_eq!(put_away(&drive, &device), [(HARBOR.to_owned(), bm.text.clone())]);
        // Both closed with a change unwritten: one is taken up now, one by the page after.
        let device = Memory::default();
        let (one, two) = (unwritten(&device), unwritten(&device));
        pollster::block_on(one.put(&account, HARBOR, &am));
        pollster::block_on(two.put(&account, HARBOR, &bm));
        device.close_pages();
        let next = unwritten(&device);
        let resumed = pollster::block_on(next.resume(&account));
        assert_eq!(resumed.iter().map(|chart| &chart.text).collect::<Vec<_>>(), [&am.text]);
        pollster::block_on(next.done(HARBOR));
        assert_eq!(put_away(&drive, &device), [(HARBOR.to_owned(), bm.text)]);
    }

    /// What the next page finds put away, every other one killed: each song and its chart.
    fn put_away(drive: &FakeDrive, device: &Memory) -> Vec<(String, String)> {
        device.close_pages();
        let next = Account::new(drive.clone(), org());
        let resumed = pollster::block_on(unwritten(device).resume(&next));
        resumed.into_iter().map(|chart| (chart.from, chart.text)).collect()
    }

    /// An older page finds a change it can't read, and changes the same song:
    /// the first is still there for a page that can.
    #[test]
    fn a_change_a_page_cant_read_waits_for_one_that_can() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        let song = read(&account, &Unsaved::default(), &entries[1]);
        let (am, bm) = (edited(&song, "Am"), edited(&song, "Bm"));
        assert!(pollster::block_on(unwritten(&device).put(&account, HARBOR, &am)));
        device.close_pages();
        let key = device
            .things
            .borrow()
            .keys()
            .find(|key| key.ends_with(HARBOR))
            .cloned()
            .expect("put away");
        let (theirs, newer) = (device.things.borrow()[&key].clone(), b"from a newer page".to_vec());
        device.things.borrow_mut().insert(key.clone(), newer.clone());
        let older = unwritten(&device);
        assert!(pollster::block_on(older.resume(&account)).is_empty());
        // Written without its being put away here: not the one that goes.
        pollster::block_on(older.done(HARBOR));
        assert_eq!(device.things.borrow().get(&key), Some(&newer));
        assert!(pollster::block_on(older.put(&account, HARBOR, &bm)));
        assert_eq!(put_away(&drive, &device), [(HARBOR.to_owned(), bm.text.clone())]);
        pollster::block_on(older.done(HARBOR));
        assert_eq!(device.things.borrow().get(&format!("{key}/unread")), Some(&newer));
        // A page that reads it.
        device.things.borrow_mut().insert(format!("{key}/unread"), theirs);
        assert_eq!(put_away(&drive, &device), [(HARBOR.to_owned(), am.text)]);
        device.close_pages();
        pollster::block_on(unwritten(&device).done(HARBOR));
        assert!(put_away(&drive, &device).is_empty());
    }

    #[test]
    fn a_change_made_while_a_write_hangs_is_on_the_device_when_the_page_is_killed() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&device), None);
            let first = edited(&read(&account, &unsaved, &entries[1]), "Am");
            let anchor = edited(&read(&account, &unsaved, &entries[0]), "Dm");
            unsaved.changed(HARBOR, first);
            drive.network(Network::Silent);
            let mut writing = std::pin::pin!(keeper.flush());
            let mut context = std::task::Context::from_waker(std::task::Waker::noop());
            assert!(writing.as_mut().poll(&mut context).is_pending(), "the write hangs");
            let second = edited(&read_of(&unsaved, HARBOR), "Bm");
            unsaved.changed(HARBOR, second.clone());
            pollster::block_on(keeper.put_away(HARBOR));
            unsaved.changed(ANCHOR, anchor.clone());
            pollster::block_on(keeper.put_away(ANCHOR));
            assert_eq!(
                put_away(&drive, &device),
                [(HARBOR.to_owned(), second.text), (ANCHOR.to_owned(), anchor.text)]
            );
        });
    }

    #[test]
    fn a_change_made_while_a_write_merges_keeps_what_was_merged() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&device), None);
            unsaved.changed(HARBOR, edited(&read(&account, &unsaved, &entries[1]), "Am"));
            // Someone adds a track; the chart changes again as the write reads that.
            let theirs = with_a_track(&stored(&drive, HARBOR));
            drive.put(&org(), &DocPath::new(HARBOR).unwrap(), session_text::to_text(&theirs));
            let second = edited(&read_of(&unsaved, HARBOR), "Bm");
            let (late, changed) = (unsaved.clone(), second.clone());
            drive.after_next_read(move || {
                late.changed(HARBOR, changed);
            });
            pollster::block_on(keeper.flush());
            let kept = stored(&drive, HARBOR);
            assert_eq!(
                (text_of(&kept), kept.tracks.len()),
                (second.text, theirs.tracks.len()),
                "both changes"
            );
            assert!(put_away(&drive, &device).is_empty(), "nothing is left to write");
        });
    }

    /// The song at `at` as this page has it, not written yet.
    fn read_of(unsaved: &Unsaved, at: &str) -> Entry {
        let chart = unsaved.latest(at).expect("not written yet");
        Entry {
            title: chart.title,
            from: at.to_owned(),
            text: chart.text,
            song: chart.song,
            snippet: false,
            unread: false,
        }
    }

    #[test]
    fn what_one_person_left_unwritten_is_not_anothers() {
        let (drive, account, entries) = account();
        let device = Memory::default();
        left_unwritten(&drive, &account, &entries, &device);
        let another = Unwritten::new(device.clone(), &org(), Some("another"));
        assert!(pollster::block_on(another.resume(&account)).is_empty());
        assert_eq!(pollster::block_on(unwritten(&device).resume(&account)).len(), 1);
    }

    #[test]
    fn a_merge_into_a_song_left_behind_leaves_the_open_chart_alone() {
        let (drive, account, entries) = account();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&Memory::default()), None);
            let anchor = read(&account, &unsaved, &entries[0]);
            let left = edited(&read(&account, &unsaved, &entries[1]), "Am");
            drive.put(
                &org(),
                &DocPath::new(HARBOR).unwrap(),
                session_text::to_text(&with_a_track(&stored(&drive, HARBOR))),
            );
            keyflow.open(&anchor);
            unsaved.changed(HARBOR, left.clone());
            pollster::block_on(keeper.flush());
            let kept = stored(&drive, HARBOR);
            assert_eq!(
                (kept.tracks.len(), text_of(&kept)),
                (with_a_track(left.song.as_ref().unwrap()).tracks.len(), left.text.clone()),
                "both changes"
            );
            let open = keyflow.live.peek().clone().expect("a document").project.latest();
            assert_eq!(
                open.project.tracks.len(),
                anchor.song.as_ref().unwrap().tracks.len(),
                "Anchor has no track of Harbor's"
            );
            assert_eq!(keyflow.chart.peek().from, ANCHOR);
        });
    }

    #[test]
    fn a_copy_of_a_song_left_behind_is_not_the_open_chart_and_the_original_stays_itself() {
        let (drive, account, entries) = account();
        in_a_window(entries.clone(), move |keyflow| {
            let unsaved = Unsaved::default();
            let keeper = Keeper::new(account.clone(), keyflow, unsaved.clone(), unwritten(&Memory::default()), None);
            let left = edited(&read(&account, &unsaved, &entries[1]), "Am");
            let theirs = edited(&entry_at(&drive, HARBOR), "F");
            drive.put(
                &org(),
                &DocPath::new(HARBOR).unwrap(),
                session_text::to_text(theirs.song.as_ref().unwrap()),
            );
            keyflow.open(&read(&account, &unsaved, &entries[0]));
            unsaved.changed(HARBOR, left.clone());
            pollster::block_on(keeper.flush());
            assert!(matches!(&*keyflow.saving.peek(), Saving::KeptAs(title) if title == "Harbor Lights (your changes)"));
            assert_eq!(keyflow.chart.peek().from, ANCHOR, "the open chart is still Anchor");
            // The original opened again and changed: its own file, not the copy's.
            let again = edited(&read(&account, &unsaved, &entries[1]), "Bm");
            unsaved.changed(HARBOR, again.clone());
            pollster::block_on(keeper.flush());
            assert_eq!(text_of(&stored(&drive, HARBOR)), again.text);
            let copy = "Studio/Songs/Harbor Lights (your changes)/Harbor Lights (your changes).session";
            assert_eq!(text_of(&stored(&drive, copy)), left.text, "the copy is as it was kept");
        });
    }

    fn entry_at(drive: &FakeDrive, at: &str) -> Entry {
        let song = stored(drive, at);
        Entry {
            title: "Harbor Lights".to_owned(),
            from: at.to_owned(),
            text: text_of(&song),
            song: Some(Box::new(song)),
            snippet: false,
            unread: false,
        }
    }

    /// Real sessions, with tracks, media, lights and envelopes: opened as a
    /// chart's document, each is still the whole song, or has no document.
    #[test]
    fn a_real_songs_document_holds_all_of_it() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../");
        for file in [
            "apps/studio/gallery/DemoSong/DemoSong.session",
            "features/ui/bench/golden-session/fixture/unbreakable.session",
            "features/lighting/shows/show-import/fixtures/out-of-the-black.session",
        ] {
            let text = std::fs::read_to_string(format!("{root}{file}")).expect("the fixture");
            let song = session_text::from_text(&text).unwrap_or_else(|why| panic!("{file}: {why}"));
            let entry = Entry {
                title: file.to_owned(),
                from: file.to_owned(),
                text: String::new(),
                song: Some(Box::new(song.clone())),
                snippet: false,
                unread: false,
            };
            let live = super::super::live::live(&entry, keyflow_pages::live::Start::Kept).unwrap_or_else(|why| panic!("{file}: {why}"));
            assert!(
                session_text::to_text(&live.project.latest().project) == session_text::to_text(&song),
                "{file}"
            );
        }
    }
}

/// The songs `tests/web/keyflow-drive.sh` puts in a throwaway Drive node:
/// `Harbor Lights.session`, and `Harbor Lights.elsewhere.session`, the same
/// song with a track added (a change made elsewhere that doesn't touch the chart).
/// Run by that script with `KEYFLOW_FIXTURE_OUT` set to an empty folder.
#[test]
#[ignore = "writes the browser check's songs: tests/web/keyflow-drive.sh runs it"]
fn write_the_browser_checks_songs_out() {
    let Some(out) = std::env::var_os("KEYFLOW_FIXTURE_OUT") else {
        return;
    };
    let created = keyflow_drive::Account::new(drive_access_fake::FakeDrive::new(), drive_access::OrgId("fixture".into()))
        .create(
            "Harbor Lights",
            |_| "Harbor Lights\n#G 92bpm 4/4\n\nVS 2\nG\nC // D //\n\nCH 1\nEm\n".to_owned(),
            |_| false,
        )
        .expect("a song");
    let out = std::path::PathBuf::from(out);
    std::fs::create_dir_all(&out).expect("the folder");
    std::fs::write(out.join("Harbor Lights.session"), session_text::to_text(&created.held.state)).expect("written");
    let with_a_track = created
        .held
        .state
        .apply_all(&[project::ProjectAction::Track(track::TrackAction::AddTrack {
            track: track::Track::new(track::TrackId(7), "Keys"),
        })])
        .expect("a track");
    std::fs::write(out.join("Harbor Lights.elsewhere.session"), session_text::to_text(&with_a_track)).expect("written");
    // Songs with a recording: a Reference track holding an audio item. Tide Table's is
    // `Media/take.mp3`, which the check puts beside it; Dune Way's, `Media/gone.mp3`, is never put.
    for (title, file) in [("Tide Table", "Media/take.mp3"), ("Dune Way", "Media/gone.mp3")] {
        let song = keyflow_drive::Account::new(drive_access_fake::FakeDrive::new(), drive_access::OrgId("fixture".into()))
            .create(title, |_| format!("{title}\n#G 120bpm 4/4\n\nVS 4\nG\nEm\nC\nD\n"), |_| false)
            .expect("a song");
        let reference = audio_item::AudioItem::new(file).item(item::ItemId(9_001), track::TrackId(9_001), 0.0, 6.0);
        let with_a_recording = song
            .held
            .state
            .apply_all(&[
                project::ProjectAction::Track(track::TrackAction::AddTrack {
                    track: track::Track::new(track::TrackId(9_001), "Reference"),
                }),
                project::ProjectAction::Item(item::ItemAction::AddItem { item: reference }),
            ])
            .expect("a reference track");
        std::fs::write(out.join(format!("{title}.session")), session_text::to_text(&with_a_recording)).expect("written");
    }
}

/// What the page tells the worklet: the files it names, and what it hears.
mod playback {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use chart_playback::piano_track;
    use item::{ItemAction, ItemId};
    use keyflow_pages::chart::OpenChart;
    use keyflow_pages::playback::Heard;
    use project::{ProjectAction, ProjectState};
    use track::{Track, TrackAction, TrackId};

    use super::super::playback::{Telling, media_id};

    #[test]
    fn a_recordings_id_is_its_path_in_the_tree() {
        assert_eq!(
            media_id(Path::new("Studio/Songs/Tide Table/Media/take.mp3")),
            "Studio/Songs/Tide Table/Media/take.mp3"
        );
        assert_eq!(media_id(Path::new("./Media/take.mp3")), "Media/take.mp3", "a dot is no folder");
        assert_eq!(
            media_id(Path::new("Studio/Songs/Tide Table/../Shared/click.wav")),
            "Studio/Songs/Shared/click.wav",
            "a `..` goes up one"
        );
        assert_eq!(media_id(Path::new("../../x.wav")), "x.wav", "past the root there is nowhere to go");
        assert_eq!(media_id(Path::new("/Studio/a.wav")), "Studio/a.wav", "a root is no folder either");
    }

    /// `text`'s chart in the folder of song A, beside a recording there.
    fn heard(text: &str) -> Heard {
        let chart = OpenChart::new("Tide", &format!("Tide\n120bpm 4/4 #C\n\nVS 2\n{text}\n"));
        let heard = keyflow_pages::playback::heard(&chart).expect("it plays");
        let made: [ProjectAction; 2] = [
            TrackAction::AddTrack {
                track: Track::new(TrackId(900), "Bass"),
            }
            .into(),
            ItemAction::AddItem {
                item: audio_item::AudioItem::new("./Media/take.mp3").item(ItemId(900), TrackId(900), 0.0, 4.0),
            }
            .into(),
        ];
        Heard {
            song: Arc::new(heard.song.apply_all(&made).expect("a recording beside it")),
            folder: PathBuf::from("Studio/Songs/A"),
            ..heard
        }
    }

    /// `before` as the engine has it once `edits` are in.
    fn edited(before: &ProjectState, edits: &[ProjectAction]) -> ProjectState {
        before.apply_all(edits).expect("edits it takes")
    }

    #[test]
    fn a_song_is_told_whole_once_and_then_what_changed_of_it() {
        let mut telling = Telling::default();
        let first = telling.next(&heard("C\nF"), 1.0);
        let song = first.song.expect("whole, the first time");
        assert!(first.edits.is_empty());
        assert_eq!(first.media, ["Studio/Songs/A/Media/take.mp3"], "named by its id");
        assert!(audio_item::sources(song.items.all()).eq(["Studio/Songs/A/Media/take.mp3"]));
        let piano = piano_track(&heard("C\nF").song);
        assert!(song.items.on(piano).next().is_some(), "its chart on the piano");

        let again = telling.next(&heard("C\nF"), 1.0);
        assert!(again.song.is_none() && again.edits.is_empty(), "nothing changed: nothing is told");

        let changed = telling.next(&heard("C\nG"), 1.0);
        assert!(changed.song.is_none(), "an edit isn't another song");
        let after = edited(&song, &changed.edits);
        let whole = Telling::default().next(&heard("C\nG"), 1.0).song.expect("whole");
        assert_eq!(after.items.all(), whole.items.all(), "and brings it to the same");

        let elsewhere = Heard {
            folder: PathBuf::from("Studio/Songs/B"),
            ..heard("C\nG")
        };
        assert!(telling.next(&elsewhere, 1.0).song.is_some(), "another folder's is another song");
    }

    #[test]
    fn the_pianos_level_is_an_edit_of_its_own_track_only() {
        let mut telling = Telling::default();
        let song = telling.next(&heard("C\nF"), 1.0).song.expect("whole");
        let level = |song: &ProjectState, track: TrackId| {
            let strip = song.mixer.strip(track);
            (strip.gain, strip.muted)
        };
        let piano = piano_track(&heard("C\nF").song);
        let halved = telling.next(&heard("C\nF"), 0.5);
        assert!(halved.song.is_none(), "a fader is no other song");
        let quieter = edited(&song, &halved.edits);
        assert_eq!(level(&quieter, piano), (0.5, false));
        assert_eq!(
            level(&quieter, TrackId(900)),
            level(&song, TrackId(900)),
            "the song's own as it was"
        );
        let silent = telling.next(&heard("C\nF"), 0.0);
        assert!(level(&edited(&quieter, &silent.edits), piano).1, "at nothing it's muted");
    }

    #[test]
    fn how_its_practised_is_told_beside_the_song() {
        let heard = Heard {
            speed: 0.5,
            looped: Some((2.0, 4.0)),
            count_in: Some((0.0, 2.4)),
            ..heard("C\nF")
        };
        let told = Telling::default().next(&heard, 1.0);
        assert_eq!((told.speed, told.looped, told.count_in), (0.5, Some((2.0, 4.0)), Some((0.0, 2.4))));
        assert!(told.counts, "with no click of its own, the metronome's counts it in");
        assert!(!told.click);
        assert_eq!(told.song.expect("whole").tempo, heard.song.tempo, "the song as it was written");
    }
}

mod marks {
    use annotations::{Anchor, AnnotationAction, Annotations, Colour, Kind, Mark, Point};
    use drive_access::OrgId;
    use drive_access_fake::{FakeDrive, Network};
    use kept_drive_access::memory::Memory;
    use keyflow_drive::Account;
    use keyflow_pages::supply::MarksKept;

    use super::super::marks::{apart, kept};

    const SONG: &str = "Studio/Songs/Harbor Lights/Harbor Lights.session";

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

    fn keep(marks: &MarksKept, mine: &Annotations) -> Annotations {
        pollster::block_on((marks.0)(SONG, mine.clone())).expect("kept")
    }

    #[test]
    fn marks_made_with_no_network_are_on_the_device_and_on_drive_when_its_back() {
        let drive = FakeDrive::new();
        let org = OrgId("band".to_owned());
        drive.add_org(org.clone());
        let on = |device: &Memory| kept(device.clone(), Some((Account::new(drive.clone(), org.clone()), "ann".to_owned())));
        let (phone, tablet) = (Memory::default(), Memory::default());
        let none = Annotations::default();
        drive.network(Network::Down);
        assert_eq!(keep(&on(&phone), &drawn(&none, 1)).marks().len(), 1);
        // The page opened again, still with none.
        assert_eq!(keep(&on(&phone), &none).marks().len(), 1, "the device kept it");
        drive.network(Network::Up);
        assert_eq!(keep(&on(&tablet), &drawn(&none, 2)).marks().len(), 1);
        assert_eq!(keep(&on(&phone), &none).marks().len(), 2, "opened with a network: the tablet's too");
        assert_eq!(keep(&on(&tablet), &none).marks().len(), 2, "and the phone's reached Drive");
    }

    #[test]
    fn marks_a_full_device_cant_keep_are_not_said_to_be() {
        let drive = FakeDrive::new();
        let org = OrgId("band".to_owned());
        drive.add_org(org.clone());
        let device = Memory::default();
        device.full.set(true);
        let marks = kept(device, Some((Account::new(drive.clone(), org), "ann".to_owned())));
        let mine = drawn(&Annotations::default(), 1);
        drive.network(Network::Down);
        assert!(pollster::block_on((marks.0)(SONG, mine.clone())).is_err());
        drive.network(Network::Up);
        assert_eq!(keep(&marks, &mine).marks().len(), 1, "on Drive they are kept");
    }

    #[test]
    fn marks_set_aside_by_a_page_that_couldnt_read_them_come_back() {
        let device = Memory::default();
        let here = || kept::<FakeDrive, Memory>(device.clone(), None);
        keep(&here(), &drawn(&Annotations::default(), 1));
        let (key, marks) = device.things.borrow_mut().pop_first().expect("kept");
        device.things.borrow_mut().insert(format!("{key}/unread"), marks);
        assert_eq!(keep(&here(), &drawn(&Annotations::default(), 2)).marks().len(), 2);
        assert_eq!(device.things.borrow().keys().collect::<Vec<_>>(), [&key], "in their place again");
    }

    #[test]
    fn someone_signed_in_marks_a_chart_that_is_only_on_this_device() {
        let (drive, device, org) = (FakeDrive::new(), Memory::default(), OrgId("band".to_owned()));
        drive.add_org(org.clone());
        let account = kept(device.clone(), Some((Account::new(drive, org), "ann".to_owned())));
        let here = || kept::<FakeDrive, Memory>(device.clone(), None);
        let marks = apart(["untitled.kf".to_owned()].into(), account, here());
        let mine = drawn(&Annotations::default(), 1);
        let on = |marks: &MarksKept, mine: &Annotations| pollster::block_on((marks.0)("untitled.kf", mine.clone()));
        assert_eq!(on(&marks, &mine), Ok(mine.clone()), "nothing is said to be wrong");
        assert_eq!(
            on(&here(), &Annotations::default()),
            Ok(mine),
            "the device's own, which go along if it moves"
        );
        assert_eq!(
            keep(&marks, &drawn(&Annotations::default(), 2)).marks().len(),
            1,
            "a song's are the account's"
        );
    }

    #[test]
    fn with_nobody_signed_in_they_stay_in_this_browser() {
        let device = Memory::default();
        let here = kept::<FakeDrive, Memory>(device.clone(), None);
        keep(&here, &drawn(&Annotations::default(), 1));
        assert_eq!(
            keep(&kept::<FakeDrive, Memory>(device, None), &Annotations::default())
                .marks()
                .len(),
            1
        );
    }
}

mod here {
    use drive_access::device::Device as _;
    use kept_drive_access::memory::Memory;
    use keyflow_pages::chart::OpenChart;

    use super::super::here::{Here, joined};
    use super::super::made_up;

    fn chart(from: &str, title: &str, text: &str) -> OpenChart {
        OpenChart {
            from: from.to_owned(),
            ..OpenChart::new(title, text)
        }
    }

    #[test]
    fn a_chart_made_with_nobody_signed_in_is_there_when_the_page_is_opened_again() {
        let device = Memory::default();
        pollster::block_on(async {
            let here = Here::new(device.clone());
            assert!(here.put(&chart("tide.kf", "Tide", "VS 4\nG")).await);
            assert!(here.put(&chart("tide.kf", "Tide", "VS 4\nG | C")).await);
            assert!(here.put(&chart("ebb.kf", "Ebb", "CH 4\nD")).await);
            let charts = Here::new(device).charts().await;
            let kept: Vec<_> = charts
                .iter()
                .map(|chart| (chart.from.as_str(), chart.title.as_str(), chart.text.as_str()))
                .collect();
            assert_eq!(
                kept,
                [("tide.kf", "Tide", "VS 4\nG | C"), ("ebb.kf", "Ebb", "CH 4\nD")],
                "each once, as last changed"
            );
        });
    }

    #[test]
    fn two_tabs_with_one_chart_each_keep_what_was_written_in_them() {
        let device = Memory::default();
        pollster::block_on(async {
            let first = Here::new(device.clone());
            assert!(first.put(&chart("tide.kf", "Tide", "VS 4\nG")).await);
            assert!(first.put(&chart("tide 2.kf", "Tide 2", "VS 4\nE")).await);
            let second = Here::new(device.clone());
            assert_eq!(second.charts().await.len(), 2);
            for text in ["VS 4\nA", "VS 4\nB"] {
                assert!(first.put(&chart("tide.kf", "Tide", text)).await);
            }
            for text in ["VS 4\nC", "VS 4\nD"] {
                assert!(second.put(&chart("tide.kf", "Tide", text)).await);
            }
            // A copy taken in a tab has both, and the other's place isn't its own by that.
            let stale = Here::new(device.clone());
            stale.charts().await;
            stale.had(&chart("tide.kf", "Tide", "VS 4\nH"));
            assert!(first.put(&chart("tide.kf", "Tide", "VS 4\nB7")).await);
            let copied = stale.all().await;
            assert!(["B7", "H"].iter().all(|text| copied.iter().any(|chart| chart.text[5..] == **text)));
            assert!(stale.put(&chart("tide.kf", "Harbor", "VS 4\nH")).await);
            assert!(first.put(&chart("tide.kf", "Tide", "VS 4\nB")).await, "its own still");
            // Both press New chart.
            assert!(first.put(&chart("untitled.kf", "Untitled", "VS 4\nF")).await);
            assert!(second.put(&chart("untitled.kf", "Untitled", "VS 4\nG")).await);
            let charts = Here::new(device).charts().await;
            let kept: Vec<_> = charts.iter().map(|chart| (chart.title.as_str(), &chart.text[5..])).collect();
            let expected = [
                ("Tide", "B"),
                ("Tide 2", "E"),
                ("Tide 3", "D"),
                ("Harbor 4", "H"),
                ("Untitled", "F"),
                ("Untitled 2", "G"),
            ];
            assert_eq!(kept, expected);
        });
    }

    #[test]
    fn a_chart_here_that_does_not_read_is_never_written_over() {
        let device = Memory::default();
        pollster::block_on(async {
            assert!(Here::new(device.clone()).put(&chart("tide.kf", "Tide", "VS 4\nG")).await);
            device.put("here/tide.kf", b"a newer page's".to_vec()).await;
            let here = Here::new(device);
            assert!(here.charts().await.is_empty());
            assert!(here.put(&chart("tide.kf", "Tide", "VS 4\nC")).await);
            assert_eq!(here.unread().await, [("tide.kf".to_owned(), b"a newer page's".to_vec())]);
            assert_eq!(here.charts().await.len(), 1);
        });
    }

    #[test]
    fn a_chart_there_was_no_room_to_list_is_not_said_to_be_kept() {
        let device = Memory::default();
        pollster::block_on(async {
            let here = Here::new(device.clone());
            let tide = chart("tide.kf", "Tide", "VS 4\nG");
            assert!(here.put(&tide).await);
            // The chart fits, and the list of what's here doesn't.
            device.remove("here/").await;
            device.full.set(true);
            assert!(!here.put(&tide).await, "no page would find it again");
            device.full.set(false);
            assert!(here.put(&tide).await);
            assert_eq!(here.charts().await.len(), 1);
        });
    }

    #[test]
    fn an_example_changed_here_is_listed_as_changed_and_new_charts_come_first() {
        let examples = made_up();
        let changed = OpenChart {
            text: "VS 4\nG".to_owned(),
            ..examples[1].opened()
        };
        let here = Here::new(Memory::default());
        let listed = pollster::block_on(async {
            here.put(&changed).await;
            here.put(&chart("tide.kf", "Tide", "VS 4\nG")).await;
            here.put(&chart("ebb.kf", "Ebb", "VS 4\nG")).await;
            joined(examples.clone(), here.charts().await)
        });
        let froms: Vec<_> = listed.iter().map(|entry| entry.from.clone()).collect();
        let expected: Vec<_> = ["ebb.kf".to_owned(), "tide.kf".to_owned()]
            .into_iter()
            .chain(examples.iter().map(|entry| entry.from.clone()))
            .collect();
        assert_eq!(froms, expected);
        assert_eq!(listed[3].text, "VS 4\nG");
        assert_eq!(listed[2].text, examples[0].text);
    }
}
