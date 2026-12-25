//! Each chart's shared document, hosted and joined.

mod live {
    //! A chart's shared document: the first to open a chart hosts it, the
    //! next joins, and what each does reaches the other.

    use std::time::{Duration, Instant};

    use project::{HistoryAction, Project as _, ProjectAction};
    use song_chart::SongChartAction;

    use crate::live::{Between, Person, document, host_folder, live, live_here};
    use keyflow_pages::live::Start;

    fn set(text: &str) -> ProjectAction {
        ProjectAction::SongChart(SongChartAction::SetChart { text: text.into() })
    }

    /// The chart's text as `copy` has it, once `until` holds (a bounded wait:
    /// the copies talk over a socket).
    fn text_once(copy: &keyflow_pages::live::Live, until: impl Fn(&str) -> bool) -> String {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let text = copy.project.latest().project.chart.text.unwrap_or_default();
            if until(&text) || Instant::now() > deadline {
                return text;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_second_to_open_a_chart_joins_the_first_and_each_undoes_their_own() {
        let dir = tempfile::tempdir().expect("a folder");
        let chart = dir.path().join("song.kf");
        let folder = dir.path().join("host");
        let ann = live(&chart, &folder, &|| Ok(vec![set("VS 2\nG\nC\n")]), &Person { name: "Ann".into() }).expect("Ann hosts");
        let bob = live(&chart, &folder, &|| Ok(Vec::new()), &Person { name: "Bob".into() }).expect("Bob joins");
        assert!(ann.keeper.is_here(), "the first hosts and saves");
        assert!(!bob.keeper.is_here(), "the second joins: {:?}", bob.keeper.with());

        assert_eq!(
            text_once(&bob, |text| text == "VS 2\nG\nC\n"),
            "VS 2\nG\nC\n",
            "the chart reaches Bob"
        );
        bob.project.execute(set("VS 2\nG\nC Em\n")).expect("Bob types");
        ann.project.execute(set("VS 2\nG D\nC\n")).expect("Ann types");
        let both = "VS 2\nG D\nC Em\n";
        assert_eq!(text_once(&ann, |text| text == both), both, "Bob's edit reaches Ann, hers kept");
        assert_eq!(text_once(&bob, |text| text == both), both, "Ann's edit reaches Bob, his kept");

        assert!(
            ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_ok(),
            "Ann's own step"
        );
        ann.project
            .execute(ProjectAction::History(HistoryAction::Redo))
            .expect("Ann's step back");
        assert!(
            ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_ok()
                && ann.project.execute(ProjectAction::History(HistoryAction::Undo)).is_err(),
            "the chart as it opened is no one's to undo"
        );
        ann.project
            .execute(ProjectAction::History(HistoryAction::Redo))
            .expect("Ann's step back");
        bob.project
            .execute(ProjectAction::History(HistoryAction::Undo))
            .expect("Bob's own step");
        let undone = "VS 2\nG D\nC\n";
        assert_eq!(
            text_once(&ann, |text| text == undone),
            undone,
            "Bob's undo takes back his edit only"
        );
    }

    #[test]
    fn two_new_charts_at_once_are_two_and_each_is_shared_where_it_is_kept() {
        let dir = tempfile::tempdir().expect("a folder");
        let (one, two) = (dir.path().join("untitled.kf"), dir.path().join("untitled-2.kf"));
        let place = |path: &std::path::Path| path.display().to_string();
        let begins = || Ok(vec![set("VS 1\nr1\n")]);
        let person = |name: &str| Person { name: name.into() };
        let new = |name: &str| document(&one, false, Start::New, &begins, &person(name), Between::Programs).expect("a document");
        let (ann, bob) = (new("Ann"), new("Bob"));
        assert_eq!(
            (ann.unshared.clone(), ann.keeper.is_here(), bob.keeper.is_here()),
            (None, true, true)
        );
        ann.project.execute(set("VS 1\nG\n")).expect("Ann types");
        assert_eq!(text_once(&bob, |_| true), "VS 1\nr1\n", "Bob's is another chart");
        assert!(ann.keep_at(&place(&one)), "Ann's is kept there");
        assert!(ann.keep_at(&place(&one)), "and there still");
        bob.project.execute(set("VS 1\nC\n")).expect("Bob types");
        assert!(!bob.keep_at(&place(&one)), "the place is taken, though no file is there yet");
        assert!(bob.keep_at(&place(&two)));

        // Another program opens Ann's, its file written: hers, joined, her steps hers.
        std::fs::write(&one, "VS 1\nG\n").expect("saved");
        let cat = live(&one, &host_folder(&one, false), &|| Ok(Vec::new()), &person("Cat")).expect("Cat joins");
        assert!(!cat.keeper.is_here(), "joined to Ann");
        assert_eq!(text_once(&cat, |text| text.contains('G')), "VS 1\nG\n");
        cat.project.execute(set("VS 1\nG Em\n")).expect("Cat types");
        assert_eq!(text_once(&ann, |text| text.contains("Em")), "VS 1\nG Em\n");
        ann.project
            .execute(ProjectAction::History(HistoryAction::Undo))
            .expect("Ann's first step");

        // Moved on: where it was is free, and this program has it at its new place.
        let three = dir.path().join("three.kf");
        assert!(bob.keep_at(&place(&three)));
        let again = document(&three, false, Start::Kept, &begins, &person("Bob"), Between::Programs).expect("open already");
        assert!(again == bob && again.open_already);
        let other = document(&two, false, Start::Kept, &begins, &person("Dan"), Between::Programs).expect("hosted afresh");
        assert!(other != bob && other.keeper.is_here());
    }

    #[test]
    fn with_no_one_to_share_with_a_chart_has_a_document_and_one_that_doesnt_read_says_why() {
        let path = std::path::Path::new("/no-such-folder-keyflow/a.kf");
        let me = Person { name: "Ann".into() };
        for start in [Start::New, Start::Kept] {
            let live = document(path, false, start, &|| Ok(vec![set("VS 1\nr1\n")]), &me, Between::NoOne).expect("a document");
            assert_eq!((live.unshared.clone(), live.keeper.is_here()), (None, true));
            assert!(
                live.project.execute(ProjectAction::History(HistoryAction::Undo)).is_err(),
                "it opened so"
            );
            live.project.execute(set("VS 1\nG\n")).expect("typed");
            assert!(live.keep_at("/anywhere.kf"));
            live.project.execute(ProjectAction::History(HistoryAction::Undo)).expect("undone");
            assert_eq!(text_once(&live, |_| true), "VS 1\nr1\n");
        }
        for between in [Between::NoOne, Between::Programs] {
            let refused = document(path, false, Start::New, &|| Err("not a song".into()), &me, between);
            assert_eq!(refused.err().as_deref(), Some("not a song"));
        }
    }

    #[test]
    fn a_joined_chart_is_kept_by_us_once_the_one_who_kept_it_closes() {
        let dir = tempfile::tempdir().expect("a folder");
        let (chart, folder) = (dir.path().join("song.kf"), dir.path().join("host"));
        let person = |name: &str| Person { name: name.into() };
        let ann = live(&chart, &folder, &|| Ok(vec![set("VS 2\nG\nC\n")]), &person("Ann")).expect("Ann hosts");
        let bob = live(&chart, &folder, &|| Ok(Vec::new()), &person("Bob")).expect("Bob joins");
        text_once(&bob, |text| text == "VS 2\nG\nC\n");
        drop(ann);
        let deadline = Instant::now() + Duration::from_secs(10);
        while !bob.keeper.is_here() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(bob.keeper.is_here(), "still saved by {:?}", bob.keeper.with());
        assert!(bob.keeper.owed() && !bob.keeper.owed(), "what Ann hadn't written is Bob's to, once");

        // And he hosts: the next to open it joins him, with all of it.
        bob.project.execute(set("VS 2\nG\nC Em\n")).expect("Bob types");
        let cat = live(&chart, &folder, &|| Ok(Vec::new()), &person("Cat")).expect("Cat joins");
        assert!(!cat.keeper.is_here(), "joined to Bob");
        assert_eq!(text_once(&cat, |text| text.contains("Em")), "VS 2\nG\nC Em\n");
    }

    /// What Session does as it plays: its playhead, on a clock of its own.
    #[test]
    fn a_joined_chart_is_where_the_other_plays() {
        use session::{Playhead, Presence, SessionAction, SessionHost as _};
        let dir = tempfile::tempdir().expect("a folder");
        let (chart, folder) = (dir.path().join("song.kf"), dir.path().join("host"));
        let ann = live(&chart, &folder, &|| Ok(vec![set("VS 2\nG\nC\n")]), &Person { name: "Ann".into() }).expect("Ann hosts");
        let bob = live(&chart, &folder, &|| Ok(Vec::new()), &Person { name: "Bob".into() }).expect("Bob joins");
        let mut heard = keyflow_pages::live::HeardAt::default();
        let mut once = |copy: &keyflow_pages::live::Live, until: &dyn Fn(Option<f64>) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                let at = copy.playing(&mut heard);
                if until(at) || Instant::now() > deadline {
                    return at;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        let plays = |playing: bool, seconds: f64| {
            let playhead = Some(Playhead {
                playing,
                seconds,
                at_ms: 1_234.0,
                rate: 1.0,
            });
            ann.host
                .act(
                    ann.me,
                    SessionAction::SetPresence {
                        presence: Presence {
                            playhead,
                            ..Presence::default()
                        },
                        at_ms: (ann.clock)(),
                    },
                )
                .expect("Ann is here");
        };
        plays(true, 8.0);
        let at = once(&bob, &|at| at.is_some()).expect("Ann's playing reaches Bob");
        assert!((8.0..18.0).contains(&at), "from where she is: {at}");
        assert!(once(&bob, &|now| now > Some(at)) > Some(at), "and on");
        plays(false, 12.0);
        assert_eq!(once(&bob, &|at| at.is_none()), None, "she stopped");
        plays(true, 3.0);
        assert_eq!(once(&ann, &|_| true), None, "the one who hosts follows nobody");
    }

    #[test]
    fn a_chart_opened_again_while_its_open_here_is_the_same_document_and_still_saves() {
        let dir = tempfile::tempdir().expect("a folder");
        let chart = dir.path().join("song.kf");
        let folder = dir.path().join("host");
        let me = Person { name: "Ann".into() };
        let first = live_here(&chart, &folder, &|| Ok(vec![set("VS 2\nG\n")]), &me).expect("hosted");
        assert!(first.keeper.is_here() && !first.open_already);
        first.project.execute(set("VS 2\nG D\n")).expect("typed");
        let again = live_here(&chart, &folder, &|| Ok(vec![set("VS 2\nG\n")]), &me).expect("the same");
        assert!(
            again.keeper.is_here() && again.open_already,
            "not its own guest: {:?}",
            again.keeper.with()
        );
        assert_eq!(text_once(&again, |text| text == "VS 2\nG D\n"), "VS 2\nG D\n", "as it was edited");
        drop(first);
        again.project.execute(set("VS 2\nG D Em\n")).expect("typed");
        assert!(again.changed() > 0);
        drop(again);
        let afresh = live_here(&chart, &folder, &|| Ok(vec![set("VS 2\nC\n")]), &me).expect("hosted afresh");
        assert!(!afresh.open_already, "closed, it's kept no longer");
        assert_eq!(text_once(&afresh, |text| text == "VS 2\nC\n"), "VS 2\nC\n");
    }
}
