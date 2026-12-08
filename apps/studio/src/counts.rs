//! What the window's thread did, counted: every span that closes on a
//! watched thread, by name (a component's render by the component's own:
//! `render:ArrangementView`), until the next [`take`]. What a scripted
//! run's budgets are checked against (`studio::harness`): counts, not
//! times, so the same run counts the same every time.

use std::cell::RefCell;
use std::collections::BTreeMap;

use tracing::span::{Attributes, Id};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

thread_local! {
    static COUNTED: RefCell<Option<BTreeMap<String, u64>>> = const { RefCell::new(None) };
}

/// Count the spans that close on this thread from now on.
pub fn watch_this_thread() {
    COUNTED.with(|counted| {
        counted.borrow_mut().get_or_insert_with(BTreeMap::new);
    });
}

/// What's been counted on this thread since the last take, and start again.
pub fn take() -> BTreeMap<String, u64> {
    COUNTED.with(|counted| counted.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default())
}

/// A span's counted name.
struct Named(String);

/// The `scope` field of Dioxus's `render` span: whose render it is.
struct Scope(Option<String>);

impl tracing::field::Visit for Scope {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        if field.name() == "scope" {
            self.0 = Some(format!("{value:?}").trim_matches('"').to_owned());
        }
    }

    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "scope" {
            self.0 = Some(value.to_owned());
        }
    }
}

/// The layer.
pub struct Counting;

impl<S> tracing_subscriber::Layer<S> for Counting
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        if !COUNTED.with(|counted| counted.borrow().is_some()) {
            return;
        }
        let name = attrs.metadata().name();
        let named = if name == "render" {
            let mut scope = Scope(None);
            attrs.record(&mut scope);
            format!("render:{}", scope.0.unwrap_or_default())
        } else {
            name.to_owned()
        };
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(Named(named));
        }
    }

    fn on_close(&self, id: Id, ctx: Context<'_, S>) {
        let Some(span) = ctx.span(&id) else { return };
        let Some(name) = span.extensions().get::<Named>().map(|named| named.0.clone()) else {
            return;
        };
        COUNTED.with(|counted| {
            if let Some(counted) = counted.borrow_mut().as_mut() {
                *counted.entry(name).or_default() += 1;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn spans_closed_here_are_counted_by_name_and_a_render_by_whose() {
        tracing::subscriber::with_default(tracing_subscriber::registry().with(Counting), || {
            watch_this_thread();
            for _ in 0..3 {
                let _span = tracing::info_span!("arrangement.publish").entered();
            }
            {
                let _span = tracing::info_span!("render", scope = "MixerPanel").entered();
            }
            let counted = take();
            assert_eq!(counted.get("arrangement.publish"), Some(&3));
            assert_eq!(counted.get("render:MixerPanel"), Some(&1));
            assert!(take().is_empty(), "taken: none since");
        });
    }
}
