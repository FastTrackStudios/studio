//! What an agent says about the mix, signed: `review.*` without a `name`
//! takes the agent's own, the document's own `comments.*` are always by it
//! (never by a person it names), and a wait for the next comment, or for an
//! export's end, lasts as long as it's asked to, however short one request
//! may be.
//!
//! Outermost, around whatever device's surface is reached: one request to
//! another device through a relay lasts half a minute at most, so a longer
//! wait is several of them.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use architect_surface::{Fault, Op, Subscription, Surface};
use comment::{Writer, ask::LONGEST_WAIT};
use render::LONGEST_BOUNCE_WAIT;
use serde_json::{Value, json};

/// The wait, by its full name.
const WAIT: &str = "review_read.wait_for_comments";
/// The wait for an export, when it's given a `within`.
const EXPORT: &str = "listen.read_bounce";
/// The longest wait, seconds, where nobody else waits for the same server.
pub const AN_HOUR: u64 = 3600;
/// The longest where others do: one request.
pub const ONE_REQUEST: u64 = LONGEST_WAIT as u64;

/// What an agent is called: what `FTS_AGENT_NAME` says, else what its
/// client says it is.
#[derive(Clone, Default)]
pub struct Name(Arc<Mutex<Option<String>>>);

impl Name {
    #[must_use]
    pub fn of_the_environment() -> Name {
        let told = std::env::var("FTS_AGENT_NAME").ok().filter(|name| !name.trim().is_empty());
        Name(Arc::new(Mutex::new(told)))
    }

    /// The client says it's `client` (`claude-code`): so called, unless it
    /// has a name.
    pub fn or_client(&self, client: &str) {
        let mut name = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if name.is_none() && !client.trim().is_empty() {
            *name = Some(spoken(client));
        }
    }

    #[must_use]
    pub fn get(&self) -> Option<String> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// `claude-code` as a name: `Claude Code`. One written as a name stays.
fn spoken(client: &str) -> String {
    if client.chars().any(|c| c.is_uppercase() || c.is_whitespace()) {
        return client.trim().to_owned();
    }
    let word = |word: &str| {
        let mut letters = word.chars();
        letters.next().map(|first| first.to_uppercase().chain(letters).collect::<String>())
    };
    client.split(['-', '_']).filter_map(word).collect::<Vec<_>>().join(" ")
}

/// `inner`, with what's said through it signed.
pub struct Signed {
    inner: Arc<dyn Surface>,
    name: Name,
    /// The longest wait, seconds.
    at_most: u64,
}

impl Signed {
    #[must_use]
    pub fn new(inner: Arc<dyn Surface>, name: Name, at_most: u64) -> Signed {
        Signed { inner, name, at_most }
    }

    /// `args` of a `comments.*` with the agent as whoever does it.
    fn by_the_agent(&self, args: &mut Value) {
        let by = json!(Writer::agent(&self.name.get().unwrap_or_default()));
        let whose = match args.get_mut("comment") {
            Some(comment) => comment,
            None => args,
        };
        if let Some(whose) = whose.as_object_mut() {
            whose.insert("by".to_owned(), by);
        }
    }

    /// `op` ([`WAIT`] or [`EXPORT`]) asked again and again until something
    /// is said, or the export is over, or the time it was given is up.
    fn wait(&self, op: &str, mut args: Value) -> Result<Value, Fault> {
        let Some(within) = args["within"].as_u64() else {
            return self.inner.call(op, args);
        };
        let is_export = op == EXPORT;
        let at_once = if is_export { LONGEST_BOUNCE_WAIT } else { LONGEST_WAIT };
        let until = Instant::now() + Duration::from_secs(within.min(self.at_most));
        loop {
            let left = until.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64;
            args["within"] = json!(left.min(u64::from(at_once)));
            let answer = self.inner.call(op, args.clone())?;
            let goes_on = if is_export {
                matches!(answer["phase"].as_str(), Some("waiting" | "running"))
            } else {
                answer["timed_out"] == true
            };
            if !goes_on || Instant::now() >= until {
                return Ok(answer);
            }
            // From where it got to; the same export, should another begin.
            let from = if is_export { "id" } else { "next" };
            args[from] = answer[from].clone();
        }
    }
}

impl Surface for Signed {
    fn ops(&self) -> &[Op] {
        self.inner.ops()
    }

    fn call(&self, op: &str, mut args: Value) -> Result<Value, Fault> {
        // By its full name, however it was asked for.
        let Ok(full) = self.inner.op(op).map(|op| op.name.clone()) else {
            return self.inner.call(op, args);
        };
        if full.starts_with("comments.") {
            self.by_the_agent(&mut args);
            return self.inner.call(&full, args);
        }
        if full == EXPORT && args.is_object() {
            return self.wait(&full, args);
        }
        if full != WAIT && !full.starts_with("review.") {
            return self.inner.call(op, args);
        }
        if args.is_null() {
            args = json!({});
        }
        if let (Some(args), Some(name)) = (args.as_object_mut(), self.name.get())
            && args.get("name").is_none_or(Value::is_null)
        {
            args.insert("name".to_owned(), json!(name));
        }
        if full == WAIT && args.is_object() {
            self.wait(&full, args)
        } else {
            self.inner.call(&full, args)
        }
    }

    fn begin_group(&self, label: &str) -> Result<(), Fault> {
        self.inner.begin_group(label)
    }

    fn end_group(&self, label: &str, keep: bool) -> Result<(), Fault> {
        self.inner.end_group(label, keep)
    }

    fn subscribe(&self, op: &str, args: Value) -> Result<Subscription, Fault> {
        self.inner.subscribe(op, args)
    }
}

#[cfg(test)]
mod tests {
    use architect_surface::Effect;

    use super::*;

    /// Answers a wait as timed out `quiet` times, then with something said.
    struct Asked {
        ops: Vec<Op>,
        heard: Mutex<Vec<(String, Value)>>,
        quiet: usize,
    }

    impl Surface for Asked {
        fn ops(&self) -> &[Op] {
            &self.ops
        }

        fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
            let mut heard = self.heard.lock().expect("alone");
            heard.push((op.to_owned(), args));
            let timed_out = heard.len() <= self.quiet;
            Ok(json!({ "timed_out": timed_out, "next": heard.len().to_string() }))
        }
    }

    fn asked(quiet: usize) -> Arc<Asked> {
        let op = |name: &str| Op::new(name, Effect::Changes, "", json!({}));
        Arc::new(Asked {
            ops: vec![
                op("review.reply"),
                op(WAIT),
                op("mixer.set_mute"),
                op("comments.add_comment"),
                op("comments.remove_comment"),
            ],
            heard: Mutex::default(),
            quiet,
        })
    }

    #[test]
    fn what_an_agent_says_is_signed_with_its_own_name() {
        let inner = asked(0);
        let name = Name::default();
        let signed = Signed::new(inner.clone(), name.clone(), AN_HOUR);
        name.or_client("claude-code");
        name.or_client("someone-else");
        for (op, args) in [
            ("review.reply", json!({ "text": "a" })),
            ("reply", json!({ "text": "b", "name": "Mixer" })),
            ("mixer.set_mute", json!({ "id": 1 })),
        ] {
            signed.call(op, args).expect("answers");
        }
        let heard = inner.heard.lock().expect("alone");
        assert_eq!(heard[0].1, json!({ "text": "a", "name": "Claude Code" }));
        assert_eq!(heard[1].1["name"], "Mixer", "the name it gave itself");
        assert_eq!(heard[2].1, json!({ "id": 1 }), "nothing else is touched");
        assert_eq!(spoken("Codex CLI"), "Codex CLI");
    }

    #[test]
    fn a_long_wait_is_asked_again_from_where_it_got_to() {
        let inner = asked(2);
        let signed = Signed::new(inner.clone(), Name::default(), AN_HOUR);
        let answer = signed.call(WAIT, json!({ "within": 600, "next": "0" })).expect("answers");
        assert_eq!(answer["timed_out"], false);
        let heard = inner.heard.lock().expect("alone");
        let asked: Vec<_> = heard
            .iter()
            .map(|(_, args)| (args["next"].as_str(), args["within"].as_u64()))
            .collect();
        assert_eq!(asked, [(Some("0"), Some(25)), (Some("1"), Some(25)), (Some("2"), Some(25))]);
    }

    /// Answers as an export that goes on for two more looks.
    struct Exporting(Vec<Op>, Mutex<Vec<Value>>);

    impl Surface for Exporting {
        fn ops(&self) -> &[Op] {
            &self.0
        }

        fn call(&self, _: &str, args: Value) -> Result<Value, Fault> {
            let mut heard = self.1.lock().expect("alone");
            heard.push(args);
            let phase = if heard.len() > 2 { "finished" } else { "running" };
            Ok(json!({ "id": 4, "phase": phase }))
        }
    }

    #[test]
    fn an_export_is_waited_for_in_one_call_however_long_it_takes() {
        let ops = vec![Op::new(EXPORT, Effect::Reads, "", json!({}))];
        let inner = Arc::new(Exporting(ops, Mutex::default()));
        let signed = Signed::new(inner.clone(), Name::default(), AN_HOUR);
        assert_eq!(signed.call(EXPORT, json!({})).expect("answers")["phase"], "running", "at once");
        let over = signed.call(EXPORT, json!({ "within": 600 })).expect("answers");
        assert_eq!(over["phase"], "finished");
        let heard = inner.1.lock().expect("alone");
        assert_eq!(
            heard[1..],
            [json!({ "within": 25 }), json!({ "within": 25, "id": 4 })],
            "the same one, and unsigned"
        );
    }

    #[test]
    fn the_documents_own_actions_are_by_the_agent_whoever_it_names() {
        let inner = asked(0);
        let name = Name::default();
        name.or_client("Mixer");
        let signed = Signed::new(inner.clone(), name, AN_HOUR);
        let ada = json!(Writer::person(2, "Ada"));
        let remove = json!({ "id": "c1", "by": ada });
        signed.call("comments.remove_comment", remove).expect("answers");
        let add = json!({ "comment": { "id": "c2", "by": ada } });
        signed.call("comments.add_comment", add).expect("answers");
        let heard = inner.heard.lock().expect("alone");
        let mixer = json!(Writer::agent("Mixer"));
        assert_eq!((&heard[0].1["by"], &heard[1].1["comment"]["by"]), (&mixer, &mixer));
    }
}
