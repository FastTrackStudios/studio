//! The comments on a mix as an agent works through them, with no window
//! open: read with what's there, left by section, answered, waited for.

use super::studio_parts;
use project::Project as _;

use comment::{Comment, CommentAction, Moment, Writer};
use serde_json::{Value, json};

use crate::{Config, Engine, Output};

fn ask(engine: &Engine, action: Value) -> Result<Value, String> {
    let action = serde_json::from_value(action).expect("an action");
    let by = session::Author::LOCAL;
    engine
        .run(actions::Request { by, action })
        .map(Option::unwrap_or_default)
        .map_err(|why| why.to_string())
}

fn song() -> Engine {
    let engine = studio_parts::start(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .unwrap();
    for action in [
        json!({"action": "track.add_track", "track": {"id": 1, "name": "Voice"}}),
        json!({"action": "item.add_item", "item": {"id": 1, "track": 1, "kind": "audio", "position": 8.0, "length": 8.0}}),
        json!({"action": "marker.add_region", "region": {"id": 1, "start": 8.0, "end": 16.0, "name": "Chorus"}}),
    ] {
        ask(&engine, action).expect("the song");
    }
    engine
}

fn says(engine: &Engine, written: u64, words: &str) -> Comment {
    let comment = Comment::new(Writer::person(2, "Ada"), written, Moment::at(9.0), words);
    let add = CommentAction::AddComment { comment: comment.clone() };
    engine.project.execute(add.into()).expect("said");
    comment
}

#[test]
fn an_agent_reads_answers_and_waits_for_comments_with_no_window_open() {
    let engine = song();
    let first = says(&engine, 5, "too loud");
    let wait = |next: &Value| json!({"action": "review_read.wait_for_comments", "next": next, "within": 0, "name": "Mixer"});

    // Never looked: what nobody has answered, at once.
    let waiting = ask(&engine, wait(&Value::Null)).unwrap();
    assert_eq!(
        (waiting["timed_out"].as_bool(), waiting["comments"][0]["id"].as_str()),
        (Some(false), Some(&*first.id.0))
    );
    assert_eq!(waiting["comments"][0]["section"], json!({"name": "Chorus", "nth": 1}));
    assert_eq!(waiting["comments"][0]["playing"], json!([{"tracks": ["Voice"]}]));

    let reply = json!({"action": "review.reply", "to": first.id, "text": "down 1.5 dB", "name": "Mixer"});
    let answered = ask(&engine, reply).unwrap();
    assert_eq!(
        (answered["open"].as_u64(), answered["comment"]["replies"][0]["by"].as_str()),
        (Some(1), Some("Mixer"))
    );
    // Its own answer is no news; what she says next is, once.
    assert_eq!(ask(&engine, wait(&waiting["next"])).unwrap()["timed_out"], true);
    let second = says(&engine, 6, "and the bass?");
    let heard = ask(&engine, wait(&waiting["next"])).unwrap();
    assert_eq!(heard["comments"].as_array().map(Vec::len), Some(1));
    assert_eq!(heard["comments"][0]["id"], json!(second.id));
    assert_eq!(ask(&engine, wait(&heard["next"])).unwrap()["timed_out"], true);

    // Ticked off and opened again by itself is no news to it either.
    for done in [true, false] {
        let mark = json!({"action": "review.mark_done", "id": first.id, "done": done, "name": "Mixer"});
        assert_eq!(ask(&engine, mark).unwrap()["comment"]["done"], done);
        let next = &ask(&engine, json!({"action": "review_read.list_comments"})).unwrap()["next"];
        if done {
            let open = json!({"action": "review.mark_done", "id": first.id, "done": false, "name": "Mixer"});
            ask(&engine, open).unwrap();
        }
        assert_eq!(ask(&engine, wait(next)).unwrap()["timed_out"], true);
    }

    // One of its own, on a whole section.
    let whole = json!({"section": "chorus"});
    let comment =
        json!({"action": "review.comment", "text": "is this the take?", "at": whole, "until": whole, "track": "voice", "name": "Mixer"});
    let left = ask(&engine, comment).unwrap();
    assert_eq!(
        (
            left["comment"]["at"]["seconds"].as_f64(),
            left["comment"]["until"]["seconds"].as_f64()
        ),
        (Some(8.0), Some(16.0))
    );
    // The people's undo leaves what an agent said, and takes back hers.
    ask(&engine, json!({"action": "history.undo"})).unwrap();
    let listed = ask(&engine, json!({"action": "review_read.list_comments"})).unwrap();
    let ids: Vec<&Value> = listed["comments"].as_array().unwrap().iter().map(|line| &line["id"]).collect();
    assert_eq!(ids, [&left["id"], &json!(first.id)]);
}

#[test]
fn what_an_agent_may_not_do_to_a_comment_is_refused_in_words() {
    let engine = song();
    let hers = says(&engine, 5, "too loud");
    let refused = |action: Value| ask(&engine, action).expect_err("refused");
    let rewrite = json!({"action": "review.rewrite", "id": hers.id, "text": "fine", "name": "Mixer"});
    assert!(refused(rewrite).contains("that comment is Ada's"));
    let nowhere = json!({"action": "review.comment", "text": "here", "at": {"section": "Bridge"}});
    assert!(refused(nowhere).contains("the sections are: Chorus"));
}
