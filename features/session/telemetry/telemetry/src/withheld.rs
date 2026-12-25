//! What a person made or is called never leaves their machine in a span.
//!
//! [`Withheld`] stands before the span exporter. Song names, chart text,
//! folders and people reach spans from hundreds of places (an action's
//! `Debug`, an error's text, a log line's words), and nothing about a song
//! title gives it away; so text goes out only under a name listed here, and
//! everything else is exported as [`WITHHELD`]. Numbers and yes/no go as they
//! are. The whole text is still printed on the machine itself (stderr).

use std::borrow::Cow;

use opentelemetry::trace::{Event, Status};
use opentelemetry::{KeyValue, Value};
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::trace::{SpanData, SpanExporter};
use opentelemetry_sdk::{Resource, trace::SpanEvents};

use crate::privacy;

/// What is exported in place of text that isn't known to be the code's own.
pub const WITHHELD: &str = "<withheld>";

/// Fields whose text is one of the code's own words ("mouse", "refused"). A
/// value that isn't one word all the same is withheld.
const WORDS: &[&str] = &[
    "code.module.name",
    "command.verb",
    "crash.app",
    "crash.arch",
    "crash.build",
    "crash.commit",
    "crash.os",
    "crash.thread",
    "crash.version",
    "fts.install_id",
    "kind",
    "layer",
    "level",
    "on",
    "otel.status_code",
    "outcome",
    "scope",
    "screenset",
    "source",
    "target",
    "thread.name",
    "tool",
];

/// Fields holding an action: its name goes, never what it was asked with.
const ACTIONS: &[&str] = &["action", "does"];

/// Fields holding a crash: free text, taken through [`privacy::scrub_message`]
/// as it is written, and once more here.
const CRASHES: &[&str] = &["crash.report", "crash.message", "crash.backtrace", "crash.location"];

/// A span exporter that sends no text but the code's own (see the module).
#[derive(Debug)]
pub struct Withheld<E> {
    to: E,
    home: Option<String>,
}

impl<E> Withheld<E> {
    pub fn new(to: E) -> Self {
        let home = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")).ok();
        Withheld { to, home }
    }
}

impl<E: SpanExporter> SpanExporter for Withheld<E> {
    fn export(&self, batch: Vec<SpanData>) -> impl Future<Output = OTelSdkResult> + Send {
        self.to
            .export(batch.into_iter().map(|span| withheld(span, self.home.as_deref())).collect())
    }

    fn shutdown_with_timeout(&self, timeout: std::time::Duration) -> OTelSdkResult {
        self.to.shutdown_with_timeout(timeout)
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.to.force_flush()
    }

    fn set_resource(&mut self, resource: &Resource) {
        self.to.set_resource(resource);
    }
}

fn withheld(mut span: SpanData, home: Option<&str>) -> SpanData {
    for attribute in &mut span.attributes {
        withhold(attribute, home);
    }
    let mut events = SpanEvents::default();
    events.dropped_count = span.events.dropped_count;
    events.events = std::mem::take(&mut span.events.events)
        .into_iter()
        .map(|event| event_withheld(event, home))
        .collect();
    span.events = events;
    for link in &mut span.links.links {
        for attribute in &mut link.attributes {
            withhold(attribute, home);
        }
    }
    if let Status::Error { description } = &mut span.status
        && !description.is_empty()
    {
        *description = Cow::Borrowed(WITHHELD);
    }
    span
}

/// An event's name is its log line with everything written into it, so what
/// goes is where the line is in the code: with the build's commit, that finds it.
fn event_withheld(mut event: Event, home: Option<&str>) -> Event {
    let at = |name: &str| {
        event
            .attributes
            .iter()
            .find(|attribute| attribute.key.as_str() == name)
            .map(|attribute| attribute.value.to_string())
    };
    event.name = match (at("code.file.path"), at("code.line.number")) {
        (Some(file), Some(line)) => Cow::Owned(format!("{}:{line}", privacy::scrub(&file, home))),
        _ => Cow::Borrowed("event"),
    };
    for attribute in &mut event.attributes {
        withhold(attribute, home);
    }
    event
}

fn withhold(attribute: &mut KeyValue, home: Option<&str>) {
    let text = match &attribute.value {
        Value::Bool(_) | Value::I64(_) | Value::F64(_) => return,
        Value::String(text) => text.as_str(),
        _ => {
            attribute.value = WITHHELD.into();
            return;
        }
    };
    let key = attribute.key.as_str();
    let kept = if WORDS.contains(&key) {
        is_word(text).then(|| text.to_string())
    } else if ACTIONS.contains(&key) {
        action_name(text)
    } else if key == "code.file.path" {
        Some(privacy::scrub(text, home))
    } else if CRASHES.contains(&key) {
        Some(privacy::scrub_message(text, home))
    } else {
        None
    };
    attribute.value = kept.unwrap_or_else(|| WITHHELD.to_string()).into();
}

fn is_word(text: &str) -> bool {
    text.len() <= 128
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-' | b':' | b'+'))
}

/// An action's name: `transport.play` as it is, and of an action printed whole
/// its variants, `Track(Rename { name: "Ada" })` being `Track.Rename`.
fn action_name(text: &str) -> Option<String> {
    if is_word(text) {
        return Some(text.to_string());
    }
    let mut names = Vec::new();
    let mut rest = text;
    while rest.starts_with(|first: char| first.is_ascii_uppercase()) {
        let end = rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
        let (name, after) = rest.split_at(end);
        // A name is followed by what it holds, or by the end of the one it is in.
        if !after.is_empty() && !after.starts_with(['(', ')', ',']) && !after.starts_with(" {") {
            break;
        }
        names.push(name);
        let Some(held) = after.strip_prefix('(') else { break };
        rest = held.trim_start(); // `{:#?}` breaks the line here
    }
    (!names.is_empty()).then(|| names.join("."))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use opentelemetry::trace::TracerProvider;
    use opentelemetry_sdk::trace::SdkTracerProvider;
    use tracing_subscriber::layer::SubscriberExt;

    use super::*;

    #[derive(Clone, Debug, Default)]
    struct Sent(Arc<Mutex<Vec<SpanData>>>);

    impl SpanExporter for Sent {
        async fn export(&self, batch: Vec<SpanData>) -> OTelSdkResult {
            self.0.lock().unwrap().extend(batch);
            Ok(())
        }
    }

    /// What goes out when `spans` runs under the layers an app has.
    fn sent(spans: impl FnOnce()) -> Vec<SpanData> {
        let out = Sent::default();
        let provider = SdkTracerProvider::builder()
            .with_simple_exporter(Withheld::new(out.clone()))
            .build();
        let layer = tracing_opentelemetry::layer().with_tracer(provider.tracer("test"));
        tracing::subscriber::with_default(tracing_subscriber::registry().with(layer), spans);
        provider.force_flush().unwrap();
        let sent = out.0.lock().unwrap().clone();
        sent
    }

    fn text(span: &SpanData, key: &str) -> String {
        let found = span.attributes.iter().find(|attribute| attribute.key.as_str() == key);
        found.unwrap_or_else(|| panic!("no {key} in {span:?}")).value.to_string()
    }

    #[derive(Debug)]
    #[allow(dead_code)] // read by `Debug`, which is the point
    enum Edit {
        Song(SongEdit),
        Undo,
    }

    #[derive(Debug)]
    #[allow(dead_code)]
    enum SongEdit {
        SetChart { text: String },
        Title(String),
    }

    #[test]
    fn nothing_a_person_wrote_goes_out() {
        let spans = sent(|| {
            let edit = Edit::Song(SongEdit::SetChart {
                text: "SECRET lyrics".into(),
            });
            let folder = "/home/ada/SECRET";
            let span = tracing::info_span!("action", action = ?edit, folder, outcome = "couldn't read SECRET", items = 3, source = "mouse");
            span.in_scope(|| {
                tracing::error!(error = %"no such song: SECRET", "failed");
                tracing::info!("opened {folder}");
            });
        });
        assert_eq!(spans.len(), 1);
        let whole = format!("{spans:?}");
        assert!(!whole.contains("SECRET") && !whole.contains("ada"), "{whole}");
        let span = &spans[0];
        assert_eq!(text(span, "action"), "Song.SetChart", "which action it was, still");
        assert_eq!(text(span, "folder"), WITHHELD);
        assert_eq!(text(span, "outcome"), WITHHELD, "an error in a field of words");
        assert_eq!((text(span, "source"), text(span, "items")), ("mouse".into(), "3".into()));
        assert!(matches!(span.status, Status::Error { .. }), "still an error: {:?}", span.status);
        assert_eq!(span.events.len(), 2);
        assert!(
            span.events[0].name.contains("withheld.rs:"),
            "where the line is: {}",
            span.events[0].name
        );
    }

    #[test]
    fn an_action_goes_by_its_name_alone() {
        assert_eq!(action_name("transport.play").as_deref(), Some("transport.play"));
        assert_eq!(action_name(&format!("{:?}", Edit::Undo)).as_deref(), Some("Undo"));
        let title = Edit::Song(SongEdit::Title("Amazing Grace".into()));
        assert_eq!(action_name(&format!("{title:?}")).as_deref(), Some("Song.Title"));
        assert_eq!(action_name(&format!("{title:#?}")).as_deref(), Some("Song.Title"));
        assert_eq!(action_name("Amazing Grace"), None, "words, not an action");
        assert_eq!(action_name("Amazing (live)"), None);
        assert_eq!(action_name("\"Amazing\""), None);
    }

    #[test]
    fn a_crash_says_where_and_hides_whose() {
        let spans = sent(|| {
            tracing::error_span!(
                "crash",
                crash.report = "app: signal\nmessage: no song \"SECRET\" in /Volumes/Ada Disk/SECRET.session\nbacktrace:\n  0: studio::open\n   at /home/ada/dev/lib.rs:42",
            )
            .in_scope(|| {});
        });
        let report = text(&spans[0], "crash.report");
        assert!(
            !report.contains("SECRET") && !report.contains("Ada") && !report.contains("ada"),
            "{report}"
        );
        assert!(report.contains("app: signal\nmessage: no song \"…\" in <path>\n"), "{report}");
        assert!(report.contains("studio::open") && report.contains("lib.rs:42"), "{report}");
    }
}
