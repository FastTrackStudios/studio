use comment::{
    Comment, CommentAction, CommentError, Moment, Writer,
    ask::{InMusic, Place, ReviewAction, WhichTrack},
};
use item::{Item, ItemId};
use marker::{MarkId, MarkerAction, Region};
use project::{ProjectAction, ProjectState};
use track::{Track, TrackId};

use crate::{Review, news, to_actions, unanswered};

/// A song at 120: a bar is 2 s. Two verses and a chorus, a kick in a drum
/// folder all through, a voice in the chorus alone.
fn song() -> ProjectState {
    let item = |id: u64, track: u64, at: f64, length: f64| Item::new(ItemId(id), TrackId(track), "audio", at, length);
    let kick = Track {
        parent: Some(TrackId(1)),
        ..Track::new(TrackId(2), "Kick")
    };
    let mut song = ProjectState::from_parts(
        [Track::new(TrackId(1), "Drums"), kick, Track::new(TrackId(3), "Voice")],
        [item(10, 2, 0.0, 24.0), item(11, 3, 8.0, 8.0)],
    );
    for (id, name, start) in [(1, "Verse", 0.0), (2, "Chorus", 8.0), (3, "Verse", 16.0)] {
        song = with(
            &song,
            MarkerAction::AddRegion {
                region: Region {
                    id: MarkId(id),
                    start,
                    end: start + 8.0,
                    name: name.to_owned(),
                    color: None,
                    lane: None,
                    number: None,
                },
            },
        );
    }
    song
}

fn with(song: &ProjectState, action: impl Into<ProjectAction>) -> ProjectState {
    song.apply(&action.into()).expect("applies")
}

fn asked(song: &ProjectState, ask: &ReviewAction, now: u64) -> (comment::CommentId, ProjectState) {
    let (id, actions) = to_actions(ask, song, now).expect("the song has it");
    let song = actions.into_iter().fold(song.clone(), |song, action| with(&song, action));
    (id, song)
}

fn at(place: Place, until: Option<Place>) -> ReviewAction {
    ReviewAction::Comment {
        text: "a word".to_owned(),
        at: place,
        until,
        track: None,
        name: Some("Claude".to_owned()),
    }
}

fn section(name: &str, nth: u32, bar: Option<i32>) -> Place {
    Place::Music(InMusic {
        section: Some(name.to_owned()),
        nth: Some(nth),
        bar,
        beat: None,
    })
}

fn person(song: &ProjectState, written: u64, seconds: f64, text: &str) -> (Comment, ProjectState) {
    let comment = Comment::new(Writer::person(7, "Ada"), written, Moment::at(seconds), text);
    let action = CommentAction::AddComment { comment: comment.clone() };
    (comment, with(song, action))
}

#[test]
fn a_place_is_said_by_bar_section_or_clock() {
    let song = song();
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let place = |place: Place, until: Option<Place>| {
        let (_, actions) = to_actions(&at(place, until), &song, 5).expect("a place");
        let [CommentAction::AddComment { comment }] = actions.as_slice() else {
            panic!("one comment: {actions:?}");
        };
        (comment.at.seconds, comment.until.map(|until| until.seconds))
    };
    assert!(near(place(Place::Seconds(7.25), None).0, 7.25));
    assert!(near(place(Place::Clock("0:07.5".to_owned()), None).0, 7.5));
    assert!(near(place(Place::Clock("1:02:03".to_owned()), None).0, 3723.0));
    assert!(near(place(section("chorus", 1, None), None).0, 8.0));
    assert!(near(place(section("Verse", 2, Some(3)), None).0, 20.0), "its 3rd bar");
    let bar = InMusic {
        bar: Some(2),
        beat: Some(3.0),
        ..InMusic::default()
    };
    assert!(near(place(Place::Music(bar), None).0, 3.0));
    let whole = place(section("Verse", 2, None), Some(section("Verse", 2, None)));
    assert!(
        near(whole.0, 16.0) && near(whole.1.expect("a range"), 24.0),
        "a section, whole: {whole:?}"
    );
}

#[test]
fn what_the_song_hasnt_is_refused_with_what_it_has() {
    let song = song();
    let why = |ask: &ReviewAction| to_actions(ask, &song, 5).expect_err("refused").to_string();
    assert_eq!(
        why(&at(section("Verse", 3, None), None)),
        "there's no Verse number 3; the sections are: Verse, Chorus, Verse"
    );
    assert!(why(&at(Place::Clock("soon".to_owned()), None)).contains("1:12.4"));
    let about = |name: &str| ReviewAction::Comment {
        text: "a word".to_owned(),
        at: Place::Seconds(1.0),
        until: None,
        track: Some(WhichTrack::Name(name.to_owned())),
        name: None,
    };
    assert_eq!(why(&about("ick")), "there's no track called ick; near it: Kick");
    let (_, actions) = to_actions(&about("voice"), &song, 5).expect("its name, however it's typed");
    assert!(matches!(&actions[..], [CommentAction::AddComment { comment }] if comment.track == Some(TrackId(3))));
    let gone = ReviewAction::MarkDone {
        id: comment::CommentId("cnothing".to_owned()),
        done: true,
        name: None,
    };
    assert!(matches!(to_actions(&gone, &song, 5), Err(CommentError::NoSuchComment { .. })));
}

#[test]
fn a_comment_is_read_with_its_section_and_what_played_there() {
    let (said, song) = person(&song(), 1_700_000_000_123, 9.0, "the voice is too loud");
    let (_, song) = person(&song, 1_700_000_001_000, 1.0, "the kick is good");
    let (reply, song) = asked(
        &song,
        &ReviewAction::Reply {
            to: said.id.clone(),
            text: "down 1.5 dB".to_owned(),
            done: None,
            name: Some("Claude".to_owned()),
        },
        1_700_000_060_000,
    );
    let read = serde_json::to_value(Review::of(&song, false, false)).expect("writes");
    assert_eq!(read["open"], 2);
    assert_eq!(
        read["comments"][0]["playing"],
        serde_json::json!([{ "in": "Drums", "tracks": ["Kick"] }])
    );
    assert_eq!(
        read["comments"][1],
        serde_json::json!({
            "id": said.id,
            "text": "the voice is too loud",
            "by": "Ada",
            "written": "2023-11-14T22:13:20Z",
            "done": false,
            "at": { "time": "0:09.0", "seconds": 9.0, "bar": 5, "beat": 3.0 },
            "section": { "name": "Chorus", "nth": 1 },
            "playing": [{ "in": "Drums", "tracks": ["Kick"] }, { "tracks": ["Voice"] }],
            "replies": [{ "id": reply, "text": "down 1.5 dB", "by": "Claude", "agent": true, "written": "2023-11-14T22:14:20Z" }],
        })
    );
    let muted = with(
        &song,
        mixer::MixerAction::SetMute {
            id: TrackId(1).into(),
            muted: true,
        },
    );
    let read = Review::of(&muted, false, false);
    assert_eq!(
        read.comments[1].playing.as_ref().map(Vec::len),
        Some(1),
        "a muted folder isn't heard"
    );
    assert_eq!(Review::of(&song, false, true).comments[0].playing, None, "brief");
}

#[test]
fn a_reply_can_tick_its_comment_off() {
    let (said, song) = person(&song(), 5, 9.0, "too loud");
    let done = ReviewAction::Reply {
        to: said.id.clone(),
        text: "turned down".to_owned(),
        done: Some(true),
        name: None,
    };
    let (_, song) = asked(&song, &done, 6);
    assert!(song.comments.get(&said.id).is_some_and(|comment| comment.done));
    assert_eq!(Review::of(&song, false, true).comments.len(), 0, "nothing open is left");
    assert_eq!(Review::of(&song, true, true).comments.len(), 1, "unless all are asked for");
}

#[test]
fn news_is_what_somebody_else_said_since() {
    let claude = Writer::agent("Claude").id;
    let empty = song();
    let (first, song) = person(&empty, 5, 9.0, "too loud");
    assert_eq!(news(&empty.comments, &song.comments, &claude).len(), 1);
    assert_eq!(unanswered(&song.comments, &claude).len(), 1);

    let reply = |text: &str, done| ReviewAction::Reply {
        to: first.id.clone(),
        text: text.to_owned(),
        done,
        name: Some("claude".to_owned()),
    };
    let (_, answered) = asked(&song, &reply("turned down", Some(true)), 6);
    assert!(
        news(&song.comments, &answered.comments, &claude).is_empty(),
        "its own words aren't news to it"
    );
    assert!(unanswered(&answered.comments, &claude).is_empty());

    let by = Writer::person(7, "Ada");
    let open = CommentAction::SetCommentDone {
        id: first.id.clone(),
        done: false,
        by: by.clone(),
    };
    let reopened = with(&answered, open);
    assert_eq!(news(&answered.comments, &reopened.comments, &claude).len(), 1, "opened again");

    let still = Comment::reply(&first, by, 9, "still loud");
    let again = with(&answered, CommentAction::AddComment { comment: still.clone() });
    let fresh = news(&answered.comments, &again.comments, &claude);
    assert_eq!(fresh.iter().collect::<Vec<_>>(), [&still.id]);
    let told = serde_json::to_value(Review::of_news(&again, &fresh)).expect("writes");
    assert_eq!(
        told["comments"].as_array().map(Vec::len),
        Some(1),
        "the whole of what it's an answer to"
    );
    assert_eq!(told["comments"][0]["replies"][1]["new"], true);
}
