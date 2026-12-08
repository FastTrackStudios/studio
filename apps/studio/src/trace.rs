//! Every span the process makes, kept and written as a trace Perfetto (or
//! `chrome://tracing`) opens: what `golden-bench --trace` gives, a frame at a
//! time, each stage under it with its fields.

use std::sync::Mutex;
use std::time::Instant;

use tracing::Subscriber;
use tracing::span::{Attributes, Id, Record};
use tracing_subscriber::Layer;
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// One span closed: its name, fields, start and length (microseconds since
/// the trace began) and the thread it ran on.
struct Closed {
    name: &'static str,
    fields: Vec<(String, String)>,
    start: f64,
    length: f64,
    thread: u64,
}

/// The layer: spans as they close.
pub struct Trace {
    began: Instant,
    closed: std::sync::Arc<Mutex<Vec<Closed>>>,
}

/// What the trace has, written when it's dropped.
pub struct Written {
    closed: std::sync::Arc<Mutex<Vec<Closed>>>,
    to: std::path::PathBuf,
}

/// A span's fields as given and recorded, and when it was last entered.
struct Open {
    fields: Vec<(String, String)>,
    entered: Option<Instant>,
}

struct Fields<'a>(&'a mut Vec<(String, String)>);

impl tracing::field::Visit for Fields<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        let value = format!("{value:?}");
        match self.0.iter_mut().find(|(name, _)| name == field.name()) {
            Some((_, was)) => *was = value,
            None => self.0.push((field.name().to_owned(), value)),
        }
    }
}

/// The layer and what writes its trace to `to` (a `.json`) when dropped.
#[must_use]
pub fn trace(to: std::path::PathBuf) -> (Trace, Written) {
    let closed = std::sync::Arc::new(Mutex::new(Vec::new()));
    (
        Trace {
            began: Instant::now(),
            closed: closed.clone(),
        },
        Written { closed, to },
    )
}

fn thread() -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::thread::current().id().hash(&mut hasher);
    hasher.finish() % 100_000
}

impl<S: Subscriber + for<'a> LookupSpan<'a>> Layer<S> for Trace {
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut fields = Vec::new();
        attrs.record(&mut Fields(&mut fields));
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(Open { fields, entered: None });
        }
    }

    fn on_record(&self, id: &Id, values: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(open) = span.extensions_mut().get_mut::<Open>()
        {
            values.record(&mut Fields(&mut open.fields));
        }
    }

    fn on_enter(&self, id: &Id, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(open) = span.extensions_mut().get_mut::<Open>()
        {
            open.entered = Some(Instant::now());
        }
    }

    fn on_exit(&self, id: &Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(id) else { return };
        let mut extensions = span.extensions_mut();
        let Some(open) = extensions.get_mut::<Open>() else { return };
        let Some(entered) = open.entered.take() else { return };
        let closed = Closed {
            name: span.name(),
            fields: open.fields.clone(),
            start: entered.duration_since(self.began).as_secs_f64() * 1e6,
            length: entered.elapsed().as_secs_f64() * 1e6,
            thread: thread(),
        };
        if let Ok(mut all) = self.closed.lock() {
            all.push(closed);
        }
    }
}

impl Drop for Written {
    fn drop(&mut self) {
        let Ok(all) = self.closed.lock() else { return };
        let events: Vec<serde_json::Value> = all
            .iter()
            .map(|closed| {
                let args: serde_json::Map<String, serde_json::Value> = closed.fields.iter().map(|(name, value)| (name.clone(), serde_json::Value::String(value.clone()))).collect();
                serde_json::json!({ "name": closed.name, "cat": "studio", "ph": "X", "ts": closed.start, "dur": closed.length, "pid": 1, "tid": closed.thread, "args": args })
            })
            .collect();
        let trace = serde_json::json!({ "traceEvents": events, "displayTimeUnit": "ms" });
        match std::fs::write(&self.to, trace.to_string()) {
            Ok(()) => eprintln!("{} spans written to {}", all.len(), self.to.display()),
            Err(why) => eprintln!("the trace wasn't written to {}: {why}", self.to.display()),
        }
    }
}
