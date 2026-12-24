//! A surface whose ops are answered on another thread: an app's screen,
//! which owns what the ops act on and polls on its own clock. The link's
//! thread calls [`Queued`]; the app drains the [`Inbox`] each tick and
//! answers there, so nothing it holds crosses a thread.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use architect_surface::{Class, Fault, Op, Retry, Surface};
use serde_json::Value;

/// How long a call waits for the app to answer (it answers on its next
/// tick; a screen asleep doesn't).
pub const ANSWER_WITHIN: Duration = Duration::from_secs(5);

/// One call waiting for the app: the op's full name, its arguments, and
/// where its answer goes.
pub struct Call {
    pub op: String,
    pub args: Value,
    answer: Sender<Result<Value, Fault>>,
}

impl Call {
    /// Answer it (a caller that gave up hears nothing).
    pub fn answer(self, answer: Result<Value, Fault>) {
        let _ = self.answer.send(answer);
    }
}

/// The app's side: the calls waiting.
pub struct Inbox(Receiver<Call>);

impl Inbox {
    /// The calls waiting now (none: an empty list, at once).
    #[must_use]
    pub fn waiting(&self) -> Vec<Call> {
        let mut calls = Vec::new();
        loop {
            match self.0.try_recv() {
                Ok(call) => calls.push(call),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return calls,
            }
        }
    }
}

/// The link's side: `ops`, each call queued for the app.
pub struct Queued {
    ops: Vec<Op>,
    calls: Mutex<Sender<Call>>,
}

impl Queued {
    /// `ops`, answered through the inbox given back.
    #[must_use]
    pub fn new(ops: Vec<Op>) -> (Arc<Queued>, Inbox) {
        let (calls, inbox) = mpsc::channel();
        (
            Arc::new(Queued {
                ops,
                calls: Mutex::new(calls),
            }),
            Inbox(inbox),
        )
    }
}

impl Surface for Queued {
    fn ops(&self) -> &[Op] {
        &self.ops
    }

    fn call(&self, op: &str, args: Value) -> Result<Value, Fault> {
        let name = architect_surface::resolve(&self.ops, op)?.name.clone();
        let (answer, answered) = mpsc::channel();
        let sent = self
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(Call { op: name, args, answer });
        if sent.is_err() {
            return Err(Fault::new(Class::Unavailable, "the app isn't answering (closed)"));
        }
        answered.recv_timeout(ANSWER_WITHIN).unwrap_or_else(|_| {
            Err(
                Fault::new(Class::Unavailable, "the app didn't answer in time (in the background, or busy)")
                    .with_retry(Retry::Later { after_ms: 2000 }),
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use architect_surface::Effect;
    use serde_json::json;

    #[test]
    fn a_call_is_answered_on_the_apps_thread_and_an_unknown_op_is_refused_at_once() {
        let (surface, inbox) = Queued::new(vec![Op::new(
            "signal.state",
            Effect::Reads,
            "What plays.",
            json!({"type": "object"}),
        )]);
        let caller = std::thread::spawn({
            let surface = surface.clone();
            move || surface.call("state", json!({}))
        });
        let call = loop {
            if let Some(call) = inbox.waiting().pop() {
                break call;
            }
            std::thread::yield_now();
        };
        assert_eq!(call.op, "signal.state");
        call.answer(Ok(json!({"patch": "Clean"})));
        assert_eq!(caller.join().expect("joined").expect("answered"), json!({"patch": "Clean"}));
        assert_eq!(surface.call("nothing", json!({})).expect_err("refused").class, Class::NotFound);
    }

    #[test]
    fn an_app_gone_says_so() {
        let (surface, inbox) = Queued::new(vec![Op::new(
            "signal.state",
            Effect::Reads,
            "What plays.",
            json!({"type": "object"}),
        )]);
        drop(inbox);
        assert_eq!(surface.call("signal.state", json!({})).expect_err("gone").class, Class::Unavailable);
    }
}
