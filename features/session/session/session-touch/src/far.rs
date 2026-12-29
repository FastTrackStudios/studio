//! A song played on another computer: the mark for the line there, and,
//! while it's down, every press refused and said to be. What's drawn is the
//! project alone, so a press that isn't sent changes nothing on screen.

use dioxus::prelude::*;
use timeline_view_model::Edit;

use crate::Touch;

/// The other computer, and the line to it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Far {
    /// The machine and its open project. Remote sets all have just one row.
    pub project: Option<(String, u64)>,
    pub delay_ms: Option<u64>,
    pub name: String,
    /// The line in a word or two, beside the song's name.
    pub says: String,
    /// Nothing said here reaches it.
    pub cut: bool,
    /// All is well. Without this and not `cut`, only the sound isn't here.
    pub heard: bool,
    /// Only a press is missing to hear it: this browser waits for one.
    pub asks: bool,
    /// The song isn't open there any more (its Session was started again);
    /// what's drawn is how it last was.
    pub closed: Option<Closed>,
}

/// A song the other computer closed.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Closed {
    pub song: String,
    /// It's on its way back.
    pub opens: bool,
    /// Why it didn't come, or what was lost with it.
    pub problem: Option<String>,
}

/// Whether a press would be lost: not for want of sound, which may come
/// seconds after the line is up.
pub fn is_down(far: Option<&Far>) -> bool {
    far.is_some_and(|far| far.cut)
}

/// The line down, and whether something was pressed since.
#[derive(Clone, Copy, PartialEq)]
pub struct Down {
    cut: Signal<bool>,
    refused: Signal<bool>,
}

impl Down {
    pub fn cut(self) -> bool {
        (self.cut)()
    }

    /// Whether a press goes through; one that doesn't is said.
    fn lets(mut self, far: ReadSignal<Option<Far>>) -> bool {
        let down = is_down(far.peek().as_ref());
        if down && !*self.refused.peek() {
            self.refused.set(true);
        }
        !down
    }
}

/// The host's [`Touch`] for the pages below, its edits refused while the
/// line is down.
pub fn use_gate() -> Down {
    let host = use_context::<Touch>();
    let far = host.far;
    let mut down = Down {
        cut: use_signal(|| is_down(far.peek().as_ref())),
        refused: use_signal(|| false),
    };
    use_effect(move || {
        let now = is_down(far.read().as_ref());
        if *down.cut.peek() != now {
            down.cut.set(now);
            down.refused.set(false);
        }
    });
    let run = use_callback(move |edit: Edit| {
        if down.lets(far) {
            host.run.call(edit);
        }
    });
    let open = use_callback(move |n: usize| {
        if down.lets(far) {
            host.open.call(n);
        }
    });
    let undo = use_callback(move |back: bool| {
        if down.lets(far) {
            host.undo.call(back);
        }
    });
    let record = use_callback(move |()| {
        if let Some(record) = host.record.filter(|_| down.lets(far)) {
            record.call(());
        }
    });
    // A drag that ends is always told: it may have begun before.
    use_context_provider(|| Touch {
        run,
        open,
        undo,
        record: host.record.map(|_| record),
        ..host
    });
    down
}

/// The line beside the song's name, on every page.
#[component]
pub fn Mark(far: Far) -> Element {
    let state = if far.cut {
        "far cut"
    } else if far.asks {
        "far asks"
    } else if far.heard {
        "far"
    } else {
        "far waits"
    };
    rsx! {
        span { class: "{state} num", "data-touch-line": "{state}", title: "{far.name}",
            i {}
            "{far.says}"
        }
    }
}

/// The line is down, over every page: it can't be missed.
#[component]
pub fn Cut(down: Down) -> Element {
    let touch = use_context::<Touch>();
    let far = touch.far.read();
    let Some(far) = far.as_ref().filter(|_| down.cut()) else {
        return rsx! {};
    };
    let Some(closed) = &far.closed else {
        return rsx! {
            div { class: "st-cut", role: "alert", "data-touch-cut": "",
                b { "Not connected to {far.name}" }
                span {
                    if (down.refused)() { "Nothing was changed. " }
                    // The second once it has taken a while (the style's).
                    span { class: "tries", span { "Trying again…" } span { "Still trying. Is it on, and online?" } }
                }
            }
        };
    };
    let opens = closed.opens;
    let problem = closed.problem.as_ref().filter(|_| !opens);
    let again = move |_| {
        // Not every window keeps a press from a button that's disabled.
        if !opens {
            touch.again.call(());
        }
    };
    rsx! {
        div { class: "st-cut closed", role: "alert", "data-touch-cut": "closed",
            b { "{closed.song} was closed on {far.name}" }
            if let Some(problem) = problem { span { "{problem}" } }
            button { "data-touch": "open-again", disabled: opens, onclick: again,
                if opens { "Opening…" } else { "Open again" }
            }
        }
    }
}
