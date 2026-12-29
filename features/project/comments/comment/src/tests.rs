extern crate std;
use alloc::vec;

use tempo_map::{TempoMap, TimeSignature};

use super::{CommentAction::*, *};

fn ana() -> Writer {
    Writer::person(7, "Ana")
}

fn claude() -> Writer {
    Writer::agent("Claude")
}

fn said(by: Writer, written: u64, at: f64, text: &str) -> Comment {
    Comment::new(by, written, Moment::at(at), text)
}

fn add(comment: &Comment) -> CommentAction {
    AddComment { comment: comment.clone() }
}

fn all(comments: &Comments) -> Vec<&str> {
    comments.all().iter().map(|comment| comment.text.as_str()).collect()
}

/// Two comments, the later in the song written first, and a reply.
fn talk() -> (Comments, Comment, Comment, Comment) {
    let kick = said(ana(), 1, 22.5, "Kick is clicky here").through(Moment::at(27.0));
    let snare = said(ana(), 2, 9.2, " Snare gets lost ");
    let louder = snare.reply(claude(), 3, "Snare up 1.5 dB");
    let comments = Comments::default()
        .apply(&add(&kick))
        .and_then(|comments| comments.apply(&add(&snare)))
        .and_then(|comments| comments.apply(&add(&louder)))
        .unwrap();
    (comments, snare, louder, kick)
}

#[test]
fn comments_are_in_song_order_each_with_its_replies() {
    let (comments, snare, louder, kick) = talk();
    assert_eq!(all(&comments), ["Snare gets lost", "Snare up 1.5 dB", "Kick is clicky here"]);
    let threads: Vec<_> = comments.threads().collect();
    assert_eq!(threads.len(), 2);
    assert_eq!((threads[0].comment, threads[0].replies), (&snare, &[louder.clone()][..]));
    assert_eq!(threads[0].last().by.name, "Claude");
    assert_eq!(comments.thread(&louder.id).unwrap().comment.id, snare.id);
    assert_eq!(kick.until, Some(Moment::at(27.0)));
}

#[test]
fn a_range_pressed_backwards_is_the_same_range_and_a_tiny_one_a_moment() {
    let back = said(ana(), 1, 27.0, "clicky").through(Moment::at(22.5));
    assert_eq!((back.at, back.until), (Moment::at(22.5), Some(Moment::at(27.0))));
    assert_eq!(said(ana(), 1, 27.0, "clicky").through(Moment::at(27.01)).until, None);
}

#[test]
fn an_id_is_one_comments_alone_and_never_a_number() {
    let ids: alloc::collections::BTreeSet<CommentId> = (0..20_000).map(|n| CommentId::of("person:7", n, "Louder")).collect();
    assert_eq!(ids.len(), 20_000);
    assert!(ids.iter().all(|id| id.0.starts_with('c') && id.0.len() == 9));
    assert_ne!(CommentId::of("person:7", 1, "Louder"), CommentId::of("person:8", 1, "Louder"));
}

#[test]
fn only_its_writer_changes_or_removes_a_comment_and_anyone_ticks_it() {
    let (comments, snare, louder, _) = talk();
    let edit = |by| EditComment {
        id: snare.id.clone(),
        text: "Snare gets lost in the chorus".into(),
        by,
    };
    let not_yours = Err(CommentError::NotYours {
        id: snare.id.clone(),
        name: "Ana".into(),
    });
    assert_eq!(comments.apply(&edit(claude())), not_yours);
    assert_eq!(all(&comments.apply(&edit(ana())).unwrap())[0], "Snare gets lost in the chorus");
    let remove = |by| RemoveComment { id: snare.id.clone(), by };
    assert_eq!(comments.apply(&remove(claude())), not_yours);
    let left = comments.apply(&remove(ana())).unwrap();
    assert_eq!(all(&left), ["Snare up 1.5 dB", "Kick is clicky here"]);
    let answer = left.get(&louder.id).unwrap();
    assert_eq!((&answer.by, answer.at, &answer.to), (&louder.by, louder.at, &None));
    // Ticked by its reply too: the two are one thing to do.
    let tick = |id: &CommentId, done| SetCommentDone {
        id: id.clone(),
        done,
        by: claude(),
    };
    let done = comments.apply(&tick(&louder.id, true)).unwrap();
    assert!(done.get(&snare.id).unwrap().done && !done.get(&louder.id).unwrap().done);
    assert_eq!(done.apply(&tick(&snare.id, false)).unwrap(), comments);
    // Only what an agent does is an agent's.
    assert!(tick(&snare.id, true).is_an_agents() && !remove(ana()).is_an_agents());
}

#[test]
fn what_isnt_a_comment_is_refused() {
    let (comments, snare, ..) = talk();
    let gone = CommentId("cgone".into());
    assert_eq!(comments.apply(&add(&said(ana(), 9, 1.0, "  "))), Err(CommentError::NoWords));
    assert_eq!(comments.apply(&add(&said(ana(), 9, f64::NAN, "x"))), Err(CommentError::NotATime));
    assert_eq!(
        comments.apply(&add(&snare)),
        Err(CommentError::CommentExists { id: snare.id.clone() })
    );
    let orphan = Comment {
        to: Some(gone.clone()),
        ..said(ana(), 9, 1.0, "yes")
    };
    assert_eq!(comments.apply(&add(&orphan)), Err(CommentError::NoSuchComment { id: gone.clone() }));
    let done = SetCommentDone {
        id: gone.clone(),
        done: true,
        by: ana(),
    };
    assert_eq!(comments.apply(&done), Err(CommentError::NoSuchComment { id: gone }));
}

/// The comment was taken back by its writer while somebody answered it.
#[test]
fn a_reply_whose_comment_is_gone_stands_on_its_own_at_its_place() {
    let (comments, snare, louder, kick) = talk();
    let left = Comments::from_parts(comments.all().iter().filter(|comment| comment.id != snare.id).cloned());
    let alone = left.get(&louder.id).unwrap();
    assert_eq!((alone.at.seconds, alone.is_reply()), (9.2, false));
    assert_eq!(left.threads().count(), 2);
    // An answer to an answer answers the comment above both; two that
    // answer each other are two comments.
    let again = Comment {
        to: Some(louder.id.clone()),
        ..said(ana(), 4, 9.2, "Better")
    };
    let deep = Comments::from_parts(comments.all().iter().cloned().chain([again]));
    assert_eq!(deep.threads().next().unwrap().replies.len(), 2);
    let ring = Comments::from_parts([
        Comment {
            to: Some(snare.id.clone()),
            ..kick.clone()
        },
        Comment {
            to: Some(kick.id.clone()),
            ..snare
        },
    ]);
    assert_eq!(ring.threads().count(), 2);
}

#[test]
fn after_a_tempo_edit_a_comment_is_on_its_beat_or_at_its_second() {
    let was = TempoMap::constant(120.0, TimeSignature::COMMON);
    let slower = TempoMap::constant(60.0, TimeSignature::COMMON);
    let (comments, ..) = talk();
    let written = comments.clone().pinned(&was, true);
    let places = |comments: &Comments| -> Vec<(f64, f64)> {
        comments
            .threads()
            .flat_map(|thread| [Some(thread.comment.at), thread.comment.until])
            .flatten()
            .map(|at| (at.seconds, at.beat.unwrap()))
            .collect()
    };
    assert_eq!(places(&written), [(9.2, 18.4), (22.5, 45.0), (27.0, 54.0)]);
    assert_eq!(
        places(&written.clone().pinned(&slower, true)),
        [(18.4, 18.4), (45.0, 45.0), (54.0, 54.0)]
    );
    assert_eq!(
        places(&written.clone().pinned(&slower, false)),
        [(9.2, 9.2), (22.5, 22.5), (27.0, 27.0)]
    );
    // Nothing moved: not a digit is different.
    assert_eq!(written.clone().pinned(&was, true), written);
}

#[test]
fn the_actions_between_two_sets_of_comments_make_one_the_other() {
    let (comments, snare, louder, kick) = talk();
    let moved = Comment {
        at: Moment::at(30.0),
        until: None,
        track: Some(TrackId(4)),
        ..kick.clone()
    };
    let edited = Comments::from_parts([
        Comment {
            text: "Snare is right now".into(),
            done: true,
            ..snare.clone()
        },
        louder.clone(),
        moved,
    ]);
    let without = Comments::from_parts([louder, kick]);
    for (from, to) in [
        (&Comments::default(), &comments),
        (&comments, &edited),
        (&edited, &comments),
        (&comments, &without),
        (&without, &comments),
        (&comments, &Comments::default()),
    ] {
        let end = from.actions_to(to).iter().try_fold(from.clone(), |now, action| now.apply(action));
        assert_eq!(end.as_ref(), Ok(to));
    }
    assert_eq!(comments.actions_to(&comments), vec![]);
}

#[test]
fn a_track_thats_gone_is_nobodys_comment() {
    let about = said(ana(), 1, 3.0, "Too loud").about(Some(TrackId(4)));
    let comments = Comments::default().apply(&add(&about)).unwrap();
    assert_eq!(comments.tracks().collect::<Vec<_>>(), [TrackId(4)]);
    assert_eq!(comments.clone().without_track(TrackId(5)), comments);
    assert_eq!(comments.without_track(TrackId(4)).get(&about.id).unwrap().track, None);
}

#[test]
fn as_json_it_reads_back_and_what_is_plain_is_left_out() {
    let (comments, snare, ..) = talk();
    let text = serde_json::to_string(&comments).unwrap();
    assert_eq!(Comments::from_parts(serde_json::from_str::<Vec<Comment>>(&text).unwrap()), comments);
    let plain = serde_json::to_value(&snare).unwrap();
    for left_out in ["to", "until", "track", "done"] {
        assert!(plain.get(left_out).is_none(), "{plain}");
    }
}

#[test]
fn an_agents_place_reads_as_it_says_it() {
    use ask::{InMusic, Place, ReviewAction};
    let place = |json: &str| serde_json::from_str::<Place>(json).unwrap();
    assert_eq!(place("72.4"), Place::Seconds(72.4));
    assert_eq!(place(r#""1:12""#), Place::Clock("1:12".into()));
    let chorus = InMusic {
        section: Some("Chorus".into()),
        nth: Some(2),
        ..InMusic::default()
    };
    assert_eq!(place(r#"{"section": "Chorus", "nth": 2}"#), Place::Music(chorus));
    assert!(serde_json::from_str::<Place>(r#"{"baar": 3}"#).is_err());
    let done: ReviewAction = serde_json::from_str(r#"{"action": "mark_done", "id": "c1"}"#).unwrap();
    assert!(matches!(done, ReviewAction::MarkDone { done: true, .. }));
}
