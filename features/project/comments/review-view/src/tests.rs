//! What the rows say, which one plays, and what sending does.

use comment::{Comment, CommentAction, Comments, Moment, Writer};
use project::ProjectState;
use track::{Track, TrackId};

use crate::list::{self, Row};
use crate::writing::Writing;

fn ada() -> Writer {
    Writer::person(2, "ada")
}

fn cleo() -> Writer {
    Writer::person(3, "Cleo")
}

fn agent() -> Writer {
    Writer::agent("Claude")
}

/// Cleo's at 9 s with the agent's answer, hers through 22 to 27 s, and a
/// song with them.
fn song() -> (ProjectState, [Comment; 3]) {
    let one = Comment::new(cleo(), 1, Moment::at(9.0), "the snare gets lost");
    let answer = one.reply(agent(), 2, "up 1.5 dB");
    let two = Comment::new(ada(), 3, Moment::at(22.0), "too clicky").through(Moment::at(27.0));
    let mut song = ProjectState::from_parts([Track::new(TrackId(1), "Drums")], []);
    for comment in [&one, &answer, &two] {
        let comment = comment.clone();
        song = song.apply(&CommentAction::AddComment { comment }.into()).expect("said");
    }
    (song, [one, answer, two])
}

fn rows() -> Vec<Row> {
    list::rows(&song().0.comments, &ada())
}

#[test]
fn a_row_says_who_and_when_and_ones_own_are_yours() {
    let rows = rows();
    let who = |row: &Row| (row.said.who.clone(), row.said.letter.clone(), row.time(0.0), row.said.own);
    assert_eq!(who(&rows[0]), ("Cleo".into(), "C".into(), "0:09".into(), false));
    assert_eq!(who(&rows[1]), ("You".into(), "Y".into(), "0:22 – 0:27".into(), true));
    assert_eq!(rows[1].time(2.0), "0:20 – 0:25", "from where the song starts");
    assert_eq!(rows[0].replies[0].who, "Claude");
    let colours = [&rows[0].said, &rows[1].said, &rows[0].replies[0]].map(|said| said.colour.clone());
    assert!(colours[0] != colours[1] && colours[1] != colours[2] && colours[0] != colours[2]);
}

#[test]
fn the_playing_one_is_the_range_its_in_or_the_moment_just_passed() {
    let rows = rows();
    let at = |seconds| list::playing(&rows, seconds).map(|row| row.at);
    assert_eq!([at(8.9), at(9.0), at(12.9), at(13.1)], [None, Some(9.0), Some(9.0), None]);
    assert_eq!([at(26.9), at(27.0)], [Some(22.0), None]);
    let near = |seconds| list::nearest(&rows, seconds, 1.0).map(|row| row.at);
    assert_eq!([near(9.8), near(15.0), near(21.5)], [Some(9.0), None, Some(22.0)]);
}

/// What `writing` sends with the song at `at`: from, to, words.
fn sent(writing: &mut Writing, at: f64) -> Option<(f64, Option<f64>, String)> {
    match writing.send(&song().0, ada(), 9, at)?.1 {
        CommentAction::AddComment { comment } => Some((comment.at.seconds, comment.until.map(|until| until.seconds), comment.text)),
        other => panic!("{other:?}"),
    }
}

/// The song plays on while it's typed: it's about where it was begun.
#[test]
fn a_comment_is_about_the_moment_it_was_begun_at() {
    let mut writing = Writing::default();
    assert_eq!(writing.asks(72.4, 0.0), "Comment at 1:12");
    writing.begin(72.4);
    assert_eq!(writing.asks(80.0, 0.0), "Comment at 1:12", "the field is pressed: it waits");
    for (typed, at) in [("t", 75.0), ("to", 78.0), ("too loud", 90.0)] {
        writing.typed(typed.to_owned(), at);
    }
    assert_eq!(sent(&mut writing, 95.0), Some((72.4, None, "too loud".into())));
    // The field is still there to type in: the next is about its first letter.
    writing.typed("n".to_owned(), 100.0);
    writing.typed("nice".to_owned(), 104.0);
    assert_eq!(sent(&mut writing, 110.0), Some((100.0, None, "nice".into())));

    // Left with nothing in it, nothing was begun; and nothing is sent.
    writing.begin(20.0);
    writing.rest();
    assert_eq!(writing.asks(30.0, 0.0), "Comment at 0:30");
    writing.typed("  ".to_owned(), 31.0);
    assert_eq!(sent(&mut writing, 32.0), None);
}

#[test]
fn a_range_is_from_one_press_to_the_next() {
    let mut writing = Writing::default();
    writing.press_range(10.0);
    assert_eq!(writing.asks(14.0, 0.0), "From 0:10 to 0:14", "it ends where the song is");
    assert_eq!(writing.lit(14.0), Some((10.0, 14.0)));
    writing.press_range(16.0);
    assert_eq!(writing.asks(40.0, 0.0), "From 0:10 to 0:16");
    writing.typed("muddy".to_owned(), 44.0);
    assert_eq!(sent(&mut writing, 50.0), Some((10.0, Some(16.0), "muddy".into())));
    assert!(!writing.has_range(), "the next is about a moment again");

    // Back in the song before the second press: the same range.
    writing.press_range(16.0);
    writing.press_range(10.0);
    assert_eq!(writing.place(0.0), (10.0, Some(16.0)));
    writing.press_range(12.0);
    assert!(!writing.has_range(), "a third press takes it off");

    // Never ended: it ends where the words were begun.
    writing.press_range(10.0);
    writing.typed("harsh".to_owned(), 13.0);
    assert_eq!(sent(&mut writing, 30.0), Some((10.0, Some(13.0), "harsh".into())));

    // Words first, then a range: from their moment on.
    writing.typed("dull".to_owned(), 5.0);
    writing.press_range(8.0);
    writing.press_range(9.0);
    assert_eq!(sent(&mut writing, 30.0), Some((5.0, Some(9.0), "dull".into())));
}

#[test]
fn a_reply_answers_the_comment_and_ones_own_words_are_changed() {
    let (song, [one, _, two]) = song();
    let rows = rows();
    let mut writing = Writing::default();
    writing.reply(&rows[0]);
    assert_eq!(writing.asks(1.0, 0.0), "Reply to Claude", "who said something last");
    assert_eq!(writing.lit(1.0), None, "it's no place of its own");
    writing.typed("better".to_owned(), 60.0);
    let (_, action) = writing.send(&song, ada(), 9, 61.0).expect("sent");
    let after = song.apply(&action.into()).expect("answered");
    let thread = after.comments.thread(&one.id).expect("there");
    assert_eq!((thread.last().text.as_str(), &thread.last().by), ("better", &ada()));

    writing.change(two.id.clone(), two.text.clone());
    writing.typed("a bit clicky".to_owned(), 60.0);
    let (id, action) = writing.send(&song, ada(), 10, 61.0).expect("sent");
    assert_eq!(id, two.id);
    let after = song.apply(&action.into()).expect("changed");
    assert_eq!(after.comments.get(&two.id).expect("there").text, "a bit clicky");
    assert!(writing.is_new());

    // Taken away while it was answered: the words aren't lost.
    writing.reply(&rows[0]);
    writing.typed("yes".to_owned(), 5.0);
    let mut gone = song.clone();
    gone.comments = Comments::default();
    assert_eq!(writing.send(&gone, ada(), 11, 6.0), None);
    assert_eq!((writing.text.as_str(), writing.is_new()), ("yes", true));
}
