//! What an agent says about the mix, signed: `review.*` without a `name`
//! takes the agent's own, and a wait for the next comment lasts as long as
//! it's asked to, however short one request may be.
//!
//! Outermost, around whatever device's surface is reached: one request to
//! another device through a relay lasts half a minute at most, so a longer
//! wait is several of them.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use architect_surface::{Fault, Op, Subscription, Surface};
use comment::ask::LONGEST_WAIT;
use serde_json::{Value, json};

/// The wait, by its full name.
const WAIT: &str = "review_read.wait_for_comments";
/// The longest wait, seconds.
const AT_MOST: u64 = 3600;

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

    fn get(&self) -> Option<String> {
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
}

impl Signed {
    #[must_use]
    pub fn new(inner: Arc<dyn Surface>, name: Name) -> Signed {
        Signed { inner, name }
    }

    /// Asked again and again until something is said, or the time it was
    /// given is up.
    fn wait(&self, mut args: Value) -> Result<Value, Fault> {
        let Some(within) = args["within"].as_u64() else {
            return self.inner.call(WAIT, args);
        };
        let until = Instant::now() + Duration::from_secs(within.min(AT_MOST));
        loop {
            let left = until.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64;
            args["within"] = json!(left.min(u64::from(LONGEST_WAIT)));
            let answer = self.inner.call(WAIT, args.clone())?;
            if answer["timed_out"] != true || Instant::now() >= until {
                return Ok(answer);
            }
            args["next"] = answer["next"].clone();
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
            self.wait(args)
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
            ops: vec![op("review.reply"), op(WAIT), op("mixer.set_mute")],
            heard: Mutex::default(),
            quiet,
        })
    }

    #[test]
    fn what_an_agent_says_is_signed_with_its_own_name() {
        let inner = asked(0);
        let name = Name::default();
        let signed = Signed::new(inner.clone(), name.clone());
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
        let signed = Signed::new(inner.clone(), Name::default());
        let answer = signed.call(WAIT, json!({ "within": 600, "next": "0" })).expect("answers");
        assert_eq!(answer["timed_out"], false);
        let heard = inner.heard.lock().expect("alone");
        let asked: Vec<_> = heard
            .iter()
            .map(|(_, args)| (args["next"].as_str(), args["within"].as_u64()))
            .collect();
        assert_eq!(asked, [(Some("0"), Some(25)), (Some("1"), Some(25)), (Some("2"), Some(25))]);
    }
}
