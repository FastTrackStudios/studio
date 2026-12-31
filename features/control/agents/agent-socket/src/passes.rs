//! What the agents reaching this app may do, and until when. A person makes
//! a pass for one by its name ([`Passes::make`]): a scope, and how long it
//! lasts. Its secret is on a card of its own the agent is started with
//! (`mcp --pass <file>`), and is kept here only as long as the app runs.
//! Any agent is stopped by its name ([`Passes::stop`]), whichever card it
//! came with, until a person lets it in again.
//!
//! Looked up for each request, never kept by a connection: a pass that ran
//! out or was taken back is refused at the next call.
//!
//! This keeps an agent to what it was asked to do. It is no wall between
//! programs of one account, which can all read the app's own card.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use actions::{Action, Effect};
use serde::{Deserialize, Serialize};
use session::Permission;

/// How much an agent may do, each with all before it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Scope {
    /// Read the song and look at the windows.
    Look,
    /// Play and stop.
    Play,
    /// Change the song, and what a window shows.
    Edit,
    /// Everything: open another song, change this device's settings.
    All,
}

impl Scope {
    /// What `action` asks for.
    #[must_use]
    pub fn of(action: &Action) -> Scope {
        let entry = action.entry();
        if entry.effect == Effect::Reads {
            return Scope::Look;
        }
        match action.needs() {
            Some(Permission::Transport) => Scope::Play,
            Some(Permission::Edit) => Scope::Edit,
            Some(Permission::Load | Permission::SetRoles) => Scope::All,
            // What a key or a macro does may be anything.
            None if matches!(entry.name.contract, "command" | "macros") => Scope::All,
            // A window's own view and its person's selection: nobody's document.
            None if entry.name.contract == "timeline" || action_surface::is_windows_own(entry) => Scope::Edit,
            None => Scope::All,
        }
    }

    /// The same for a request that is no action, by what it's called on the
    /// wire (`look`, `point`…).
    #[must_use]
    pub fn of_request(request: &serde_json::Value) -> Scope {
        let has = |name: &str| request.get(name).is_some_and(|asked| !asked.is_null());
        let presses = request
            .pointer("/look/press")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|press| !press.is_empty());
        if has("settings") || has("deliver_album") {
            Scope::All
        } else if (has("look") && !presses) || has("windows") || has("master_history") {
            Scope::Look
        } else {
            Scope::Edit
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Scope::Look => "look",
            Scope::Play => "play",
            Scope::Edit => "edit",
            Scope::All => "all",
        }
    }
}

/// Why an agent's call isn't run.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Held {
    #[error("{agent} was stopped by a person here: ask them before going on")]
    Stopped { agent: String },
    #[error("{agent}'s pass has run out: ask for a new one")]
    RanOut { agent: String },
    #[error("{agent}'s pass was taken back")]
    TakenBack { agent: String },
    #[error("{agent}'s pass is to {}, and this needs one to {}", has.word(), needs.word())]
    OutOfScope { agent: String, has: Scope, needs: Scope },
}

/// A pass, as anyone may see it: never its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Pass {
    pub agent: String,
    pub scope: Scope,
    /// When it runs out, seconds since 1970. None: with the app.
    pub until: Option<u64>,
}

struct Kept {
    pass: Pass,
    secret: String,
}

/// Who a connection is let in as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Standing {
    /// With the app's own card.
    Card,
    /// With the pass made for this agent.
    Agent(String),
}

/// The passes made and the agents stopped, for as long as the app runs.
pub struct Passes {
    kept: Mutex<Vec<Kept>>,
    stopped: Mutex<BTreeSet<String>>,
    now: fn() -> u64,
}

impl Default for Passes {
    fn default() -> Passes {
        Passes::at(|| {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |since| since.as_secs())
        })
    }
}

impl Passes {
    /// With `now` as the clock, seconds since 1970.
    #[must_use]
    pub fn at(now: fn() -> u64) -> Passes {
        Passes {
            kept: Mutex::default(),
            stopped: Mutex::default(),
            now,
        }
    }

    /// A pass for `agent`, in place of any it had: its secret, for its card.
    ///
    /// # Errors
    /// No random numbers to be had.
    pub fn make(&self, agent: &str, scope: Scope, lasts_s: Option<u64>) -> std::io::Result<String> {
        let secret = crate::mint()?;
        let pass = Pass {
            agent: agent.trim().to_owned(),
            scope,
            until: lasts_s.map(|lasts| (self.now)().saturating_add(lasts)),
        };
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner).remove(&pass.agent);
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|kept| kept.pass.agent != pass.agent);
        kept.push(Kept {
            pass,
            secret: secret.clone(),
        });
        Ok(secret)
    }

    /// `agent` does nothing more here: its pass is taken back, and a call it
    /// makes with the app's own card is refused too.
    pub fn stop(&self, agent: &str) {
        self.kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|kept| kept.pass.agent != agent);
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner).insert(agent.to_owned());
    }

    /// `agent` may go on (with the app's card, or a new pass).
    pub fn let_in(&self, agent: &str) {
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner).remove(agent);
    }

    #[must_use]
    pub fn is_stopped(&self, agent: &str) -> bool {
        self.stopped.lock().unwrap_or_else(PoisonError::into_inner).contains(agent)
    }

    /// Everyone stopped, by name.
    #[must_use]
    pub fn stopped(&self) -> Vec<String> {
        self.stopped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .cloned()
            .collect()
    }

    /// The passes that still hold.
    #[must_use]
    pub fn all(&self) -> Vec<Pass> {
        let now = (self.now)();
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter()
            .map(|kept| kept.pass.clone())
            .filter(|pass| pass.until.is_none_or(|until| now < until))
            .collect()
    }

    /// Whose pass `offered` is.
    pub(crate) fn whose(&self, offered: &str) -> Option<String> {
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        kept.iter()
            .find(|kept| crate::opens(&kept.secret, offered))
            .map(|kept| kept.pass.agent.clone())
    }

    /// Whether whoever came in as `standing`, calling itself `named`, may
    /// do what needs `needs`, now.
    ///
    /// # Errors
    /// Stopped, its pass run out or taken back, or not for this.
    pub fn check(&self, standing: &Standing, named: Option<&str>, needs: Scope) -> Result<(), Held> {
        let agent = match standing {
            Standing::Card => named,
            Standing::Agent(agent) => Some(agent.as_str()),
        };
        let Some(agent) = agent else { return Ok(()) };
        let called = || agent.to_owned();
        if self.is_stopped(agent) {
            return Err(Held::Stopped { agent: called() });
        }
        if *standing == Standing::Card {
            return Ok(());
        }
        let kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Kept { pass, .. }) = kept.iter().find(|kept| kept.pass.agent == agent) else {
            return Err(Held::TakenBack { agent: called() });
        };
        if pass.until.is_some_and(|until| (self.now)() >= until) {
            return Err(Held::RanOut { agent: called() });
        }
        if needs > pass.scope {
            return Err(Held::OutOfScope {
                agent: called(),
                has: pass.scope,
                needs,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    fn mix() -> Standing {
        Standing::Agent("Mix".into())
    }

    #[test]
    fn a_pass_does_what_its_scope_says_and_no_more() {
        let passes = Passes::default();
        let secret = passes.make("Mix", Scope::Edit, None).expect("a pass");
        assert_eq!(passes.whose(&secret).as_deref(), Some("Mix"));
        assert_eq!(passes.whose("nothing"), None);
        for needs in [Scope::Look, Scope::Play, Scope::Edit] {
            assert_eq!(passes.check(&mix(), None, needs), Ok(()));
        }
        let refused = passes.check(&mix(), None, Scope::All).expect_err("not for this");
        assert_eq!(refused.to_string(), "Mix's pass is to edit, and this needs one to all");
    }

    #[test]
    fn a_pass_runs_out_at_its_time() {
        // layout:allow(static) the clock this test moves
        static NOW: AtomicU64 = AtomicU64::new(100);
        let passes = Passes::at(|| NOW.load(Ordering::Relaxed));
        passes.make("Mix", Scope::Look, Some(60)).expect("a pass");
        NOW.store(159, Ordering::Relaxed);
        assert_eq!(passes.check(&mix(), None, Scope::Look), Ok(()));
        assert_eq!(passes.all().len(), 1);
        NOW.store(160, Ordering::Relaxed);
        assert_eq!(passes.check(&mix(), None, Scope::Look), Err(Held::RanOut { agent: "Mix".into() }));
        assert!(passes.all().is_empty());
    }

    #[test]
    fn a_stopped_agent_is_refused_whichever_card_it_came_with() {
        let passes = Passes::default();
        let first = passes.make("Mix", Scope::All, None).expect("a pass");
        passes.stop("Mix");
        let stopped = Err(Held::Stopped { agent: "Mix".into() });
        assert_eq!(passes.check(&mix(), None, Scope::Look), stopped);
        assert_eq!(passes.check(&Standing::Card, Some("Mix"), Scope::Look), stopped);
        assert_eq!(passes.whose(&first), None, "its secret opens nothing");
        assert_eq!(passes.check(&Standing::Card, Some("Other"), Scope::All), Ok(()));
        assert_eq!(
            passes.check(&Standing::Card, None, Scope::All),
            Ok(()),
            "a person's own command line"
        );
        passes.let_in("Mix");
        assert_eq!(passes.check(&Standing::Card, Some("Mix"), Scope::Edit), Ok(()));
        assert_eq!(
            passes.check(&mix(), None, Scope::Look),
            Err(Held::TakenBack { agent: "Mix".into() })
        );
    }

    #[test]
    fn an_action_needs_what_it_does() {
        let of = |name: &str, args: serde_json::Value| {
            let mut value = args;
            value["action"] = name.into();
            let value = serde_json::from_value(value).expect("a value");
            Scope::of(&Action::from_value(value).expect("an action"))
        };
        let none = || serde_json::json!({});
        assert_eq!(of("read.get_transport", none()), Scope::Look);
        assert_eq!(of("transport.play", none()), Scope::Play);
        assert_eq!(of("mixer.set_volume", serde_json::json!({ "id": 1, "gain": 0.5 })), Scope::Edit);
        assert_eq!(of("timeline.scroll_to", serde_json::json!({ "at": 1.0 })), Scope::Edit);
        assert_eq!(of("command.play", none()), Scope::All);
        assert_eq!(of("project_file.save_session", none()), Scope::All);
        assert_eq!(Scope::of_request(&serde_json::json!({ "look": {} })), Scope::Look);
        assert_eq!(Scope::of_request(&serde_json::json!({ "look": { "press": ["[a]"] } })), Scope::Edit);
        assert_eq!(Scope::of_request(&serde_json::json!({ "settings": {} })), Scope::All);
    }
}
