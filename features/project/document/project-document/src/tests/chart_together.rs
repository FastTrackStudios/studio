//! One chart two people change at once: every copy reads the chart that holds
//! both changes, and the next edit is made on it and written with it.

use crate::ProjectDocument;
use chart::ChartAction;
use project::{HistoryAction, ProjectAction, ProjectState};
use song_chart::SongChartAction;

const CHART: &str = "#C 120bpm 4/4\n\nVS 4\nC\nF\nG\nC\n\nCH 4\nF\nG\nC\nC\n";

fn edits(song: &ProjectState, edit: ChartAction) -> Vec<ProjectAction> {
    session_chart::edit(song, &edit).expect("the chart takes it")
}

fn after(song: &ProjectState, edit: ChartAction) -> ProjectState {
    song.apply_all(&edits(song, edit)).expect("the song takes it")
}

fn chord(bar: u32, chord: &str) -> ChartAction {
    ChartAction::SetChord {
        bar,
        beat: 1,
        chord: chord.into(),
    }
}

fn two_bars() -> ChartAction {
    ChartAction::InsertBars {
        before: 2,
        bars: "Dm\nGm".into(),
    }
}

fn text(song: &ProjectState) -> String {
    session_chart::text_of(song, &session_chart::open(song).expect("a chart"))
}

/// A song whose chart has been edited: its text is in the form an edit leaves.
fn song() -> ProjectState {
    let typed = after(&ProjectState::default(), ChartAction::SetChartText { text: CHART.into() });
    after(&typed, chord(8, "Am"))
}

/// Bring two copies up to date with each other.
fn sync(a: &ProjectDocument, b: &ProjectDocument) {
    let (for_b, for_a) = (a.missing_from(&b.version()), b.missing_from(&a.version()));
    a.import_all(&[for_a]);
    b.import_all(&[for_b]);
}

/// Two copies of one song: one's put two bars in where the other's set the
/// chord of a later bar, neither having seen the other's.
fn joined() -> (ProjectDocument, ProjectDocument) {
    changed_at_once(two_bars(), chord(4, "Em"))
}

fn changed_at_once(one: ChartAction, other: ChartAction) -> (ProjectDocument, ProjectDocument) {
    let (a, b) = (ProjectDocument::new(1), ProjectDocument::new(2));
    let mut made = song().building_actions();
    made.extend(
        song()
            .chart
            .document
            .map(|document| SongChartAction::SetDocument { document }.into()),
    );
    a.execute_all(&made).expect("written");
    sync(&a, &b);
    a.execute_all(&edits(&a.state(), one)).expect("a's");
    b.execute_all(&edits(&b.state(), other)).expect("b's");
    sync(&a, &b);
    (a, b)
}

fn both() -> ProjectState {
    after(&after(&song(), chord(4, "Em")), two_bars())
}

#[test]
fn both_copies_read_the_chart_with_both_changes() {
    let (a, b) = joined();
    assert_eq!(a.state(), b.state());
    assert_eq!(text(&a.state()), text(&both()));
    let layout = |song: &ProjectState| song.items.all().iter().map(|item| (item.position, item.length)).collect::<Vec<_>>();
    assert_eq!(layout(&a.state()), layout(&both()), "its bars are laid for it");
}

#[test]
fn the_next_edit_is_made_on_it_and_writes_it() {
    let (a, b) = joined();
    let expected = after(&a.state(), chord(1, "Am"));
    a.execute_all(&edits(&a.state(), chord(1, "Am"))).expect("a's next");
    assert_eq!(a.state(), expected);
    sync(&a, &b);
    assert_eq!(b.state(), expected);
    let new = ProjectDocument::new(3);
    sync(&a, &new);
    assert_eq!(new.state(), expected, "one who opens it now reads the same");
}

/// Each gave the bars they put in the same next numbers.
#[test]
fn bars_both_put_in_are_all_there_once_and_after_the_next_edit() {
    let four = ChartAction::InsertBars {
        before: 4,
        bars: "Bb\nEb\nAb\nDb".into(),
    };
    let (a, b) = changed_at_once(two_bars(), four.clone());
    assert_eq!(text(&a.state()), text(&after(&after(&song(), four), two_bars())));
    for _ in 0..2 {
        let expected = after(&a.state(), chord(1, "Am"));
        a.execute_all(&edits(&a.state(), chord(1, "Am"))).expect("a's next");
        sync(&a, &b);
        assert_eq!((a.state(), b.state()), (expected.clone(), expected));
        a.execute_all(&edits(&a.state(), two_bars())).expect("a's bars");
    }
}

#[test]
fn an_undo_takes_back_only_its_own_change() {
    let (a, b) = joined();
    a.execute_all(&[ProjectAction::History(HistoryAction::Undo)]).expect("a's step");
    sync(&a, &b);
    assert_eq!(text(&a.state()), text(&after(&song(), chord(4, "Em"))));
    assert_eq!(a.state(), b.state());
}

/// A window reads on a thread of its own, and is given what that thread read.
#[test]
fn a_window_reading_apart_shows_it_and_edits_it() {
    let (a, _) = joined();
    let window = ProjectDocument::new(4);
    window.read_apart(4);
    window.import_all(&[a.missing_from(&window.version())]);
    let from = std::time::Instant::now();
    while !window.latest().current && from.elapsed() < std::time::Duration::from_secs(5) {
        std::thread::yield_now();
    }
    assert_eq!(window.latest().project, a.state());
    let expected = after(&a.state(), chord(1, "Am"));
    window.execute_all(&edits(&window.state(), chord(1, "Am"))).expect("the window's");
    sync(&a, &window);
    assert_eq!(a.state(), expected);
}
