//! The page a set is run from, on a phone, a tablet and a computer: where
//! the song is and what's queued with its bars to go, its sections to jump
//! to, what the section does next (round and round, once more, the next one
//! left out), what's called to the band, how the set stops, the click, the count and the guide, the
//! song after and whether it's ready, the song's stems, the pad and the
//! tempo tonight, and whether the computer is well.
//!
//! What it says is [`model::shown`]'s, from plain values; what a press asks
//! for is a function of [`press`], one a control: the setlist contract's own
//! actions (`perform.*`), so a key, a pedal and a script do the same. A
//! press that would be heard at once while the set plays (to another song,
//! a stop now, a section now) needs a hold.

pub mod model;
pub mod press;
#[cfg(test)]
mod tests;

use call::{CallAction, CallKind};
use dioxus::prelude::*;
use setlist::{PerformAction, StopWhen};

use model::{Health, Listed, Shown, Where};
use press::{Ask, HOLD_MS};

/// Narrower than this it's one column, a phone's; wider than the second,
/// three.
const ONE: f64 = 600.0;
const THREE: f64 = 1_000.0;

/// What every press needs: the time, and where it goes.
#[derive(Clone, Copy)]
struct Asking {
    now_ms: Callback<(), f64>,
    ask: Callback<Ask>,
}

impl Asking {
    fn perform(self, action: PerformAction) {
        self.ask.call(Ask::Perform(action));
    }
}

/// A press, and whether the finger stayed down.
#[component]
fn Press(
    #[props(default)] class: &'static str,
    #[props(default)] on: bool,
    #[props(default)] disabled: bool,
    /// What the page's tests, and a remote, find it by.
    #[props(into)]
    name: String,
    #[props(into)] label: String,
    onpress: EventHandler<bool>,
    children: Element,
) -> Element {
    let mut down = use_signal(|| None::<f64>);
    let Asking { now_ms, .. } = use_context();
    rsx! {
        button {
            class: "sp-press {class}",
            "data-perform": "{name}",
            aria_label: "{label}",
            aria_pressed: if on { "true" } else { "false" },
            disabled,
            onpointerdown: move |_| down.set(Some(now_ms.call(()))),
            onclick: move |_| {
                let held = down.take().is_some_and(|since| now_ms.call(()) - since >= HOLD_MS);
                if !disabled {
                    onpress.call(held);
                }
            },
            {children}
        }
    }
}

fn bars(count: i32) -> String {
    format!("{count} {}", if count == 1 { "bar" } else { "bars" })
}

/// The page over `shown` (none: no set is open), `width` px wide till it's
/// measured. What's pressed goes to `on_ask`.
#[component]
pub fn PerformerPage(shown: ReadSignal<Option<Shown>>, width: f64, now_ms: Callback<(), f64>, on_ask: EventHandler<Ask>) -> Element {
    let mut drawn = use_signal(|| None::<f64>);
    let across = drawn().unwrap_or(width);
    let columns = if across < ONE {
        "one"
    } else if across < THREE {
        "two"
    } else {
        "three"
    };
    use_context_provider(|| Asking { now_ms, ask: on_ask });
    let page = shown.read();
    rsx! {
        style { {include_str!("performer.css")} }
        div {
            class: "sp {columns}",
            "data-performer": columns,
            onresize: move |event| {
                if let Ok(size) = event.get_content_box_size()
                    && size.width > 1.0
                    && *drawn.peek() != Some(size.width)
                {
                    drawn.set(Some(size.width));
                }
            },
            if let Some(page) = page.as_ref() {
                Well { health: page.health.clone() }
                NowPlaying { page: page.clone() }
                div { class: "sp-columns",
                    div { class: "sp-column",
                        Sections { page: page.clone() }
                        Next { page: page.clone() }
                    }
                    if across >= ONE {
                        div { class: "sp-column",
                            Tonight { page: page.clone() }
                            if across < THREE { Songs { page: page.clone() } }
                        }
                    } else {
                        Tonight { page: page.clone() }
                    }
                    if across >= THREE {
                        div { class: "sp-column", Songs { page: page.clone() } }
                    }
                }
                Moves { page: page.clone() }
            } else {
                p { class: "sp-none", "Open a setlist to play it from here." }
            }
        }
    }
}

/// What's wrong with the computer, over everything; well, one quiet line.
#[component]
fn Well(health: Health) -> Element {
    let Asking { ask, .. } = use_context();
    let mut quiet = Vec::new();
    if let Some(load) = health.load {
        quiet.push(format!("Sound {load}%"));
    }
    if let Some(minutes) = health.minutes_left {
        quiet.push(if minutes >= 120 {
            format!("{} h of disk", minutes / 60)
        } else {
            format!("{minutes} min of disk")
        });
    }
    rsx! {
        if health.lost {
            div { class: "sp-lost", role: "alert", "data-performer-lost": "", "The sound card is gone: nothing is heard" }
        }
        div { class: "sp-health", "data-performer-health": "",
            if health.dropouts > 0 {
                b { if health.dropouts == 1 { "1 dropout" } else { "{health.dropouts} dropouts" } }
            }
            span { {quiet.join(" · ")} }
            Press { name: "show", label: "Show: check, lock and record the set", onpress: move |_| ask.call(Ask::Show), "Show" }
        }
    }
}

#[component]
fn NowPlaying(page: Shown) -> Element {
    let now = &page.now;
    let (at, long) = &page.clock;
    rsx! {
        div { class: "sp-now",
            div { class: "sp-song",
                span { class: "title", "{page.title}" }
                if let Some(key) = &page.key { span { "{key}" } }
                span { "data-performer-tempo": "", "{page.tempo}" }
                span { "{page.meter}" }
                span { class: "clock", "{at} / {long}" }
            }
            div { class: "sp-section",
                b { "data-performer-now": "", if now.name.is_empty() { "–" } else { "{now.name}" } }
                if page.vamping { i { "round and round" } }
                if now.bars > 0 { span { "bar {now.bar} of {now.bars}" } }
            }
            div { class: "sp-through", div { style: "width:{now.progress * 100.0}%;" } }
            div { class: "sp-coming", "data-performer-queued": "",
                if let Some(coming) = &page.queued {
                    b { "{coming.what}" }
                    span { "in {bars(coming.bars)}" }
                    if coming.late { i { "a bar late" } }
                }
            }
        }
    }
}

#[component]
fn Sections(page: Shown) -> Element {
    let asking: Asking = use_context();
    let held = page.clone();
    rsx! {
        div { class: "sp-list", "data-performer-sections": "{page.sections.len()}",
            for section in page.sections.clone() {
                Press {
                    key: "{section.region}",
                    class: match (section.queued, section.at) {
                        (true, _) => "row queued",
                        (_, Where::Past) => "row past",
                        (_, Where::Now) => "row now",
                        (_, Where::Ahead) => "row",
                    },
                    name: "section-{section.region}",
                    label: if section.queued { format!("Don't go to {}", section.name) } else { format!("{} next; hold: now", section.name) },
                    on: section.at == Where::Now,
                    onpress: {
                        let (page, section) = (held.clone(), section.clone());
                        move |down| asking.perform(press::section(&page, &section, down))
                    },
                    span { class: "n", "{section.name}" }
                    span { class: "b", "{section.bars}" }
                }
            }
        }
    }
}

#[component]
fn Next(page: Shown) -> Element {
    let asking: Asking = use_context();
    let Some(next) = page.next.clone() else {
        return rsx! { p { class: "sp-last", "The last song" } };
    };
    let words = if page.rolls_on { "Goes on into" } else { "Then" };
    rsx! {
        Press {
            class: "row next",
            name: "next-song",
            label: if page.playing { format!("Hold to go to {}", next.title) } else { format!("To {}", next.title) },
            onpress: {
                let entry = next.entry;
                move |down| if let Some(action) = press::song(&page, entry, down) { asking.perform(action) }
            },
            span { class: "n", small { "{words}" } "{next.title}" }
            Readiness { song: next }
        }
    }
}

#[component]
fn Readiness(song: Listed) -> Element {
    rsx! { span { class: if song.ready.is_well() { "ready" } else { "ready wrong" }, {song.ready.words()} } }
}

#[component]
fn Songs(page: Shown) -> Element {
    let asking: Asking = use_context();
    let held = page.clone();
    rsx! {
        div { class: "sp-list", "data-performer-songs": "{page.songs.len()}",
            for (n, song) in page.songs.clone().into_iter().enumerate() {
                Press {
                    key: "{song.entry.0}",
                    class: match song.current { true => "row now", false => "row" },
                    name: "song-{song.entry.0}",
                    label: "{song.title}",
                    on: song.current,
                    onpress: {
                        let (page, entry) = (held.clone(), song.entry);
                        move |down| if let Some(action) = press::song(&page, entry, down) { asking.perform(action) }
                    },
                    span { class: "b", "{n + 1}" }
                    span { class: "n", "{song.title}" }
                    if !song.current { Readiness { song } }
                }
            }
        }
    }
}

/// `+1.0 dB`.
fn decibels(db: f64) -> String {
    if db == 0.0 { "0 dB".into() } else { format!("{db:+.1} dB") }
}

/// What's only so tonight: the tempo, the pad and the stems.
#[component]
fn Tonight(page: Shown) -> Element {
    let asking: Asking = use_context();
    let shown = use_memo(use_reactive!(|page| page));
    let changed = page.stems.iter().any(|stem| stem.muted || stem.db != 0.0)
        || page.cues.iter().any(|cue| !cue.on && !cue.silent && cue.stem.is_some());
    let nudge = if page.nudge == 0.0 {
        "The song's".to_owned()
    } else {
        format!("{:+.1} %", page.nudge)
    };
    rsx! {
        div { class: "sp-list tonight", "data-performer-tonight": "",
            div { class: "row",
                span { class: "n", "Tempo" }
                Press { class: "step", name: "slower", label: "Slower", onpress: move |_| asking.perform(press::nudge(&shown.peek(), false)), "−" }
                Press { class: "figure", name: "own-tempo", label: "The song's own tempo", disabled: page.nudge == 0.0, onpress: move |_| asking.perform(PerformAction::ResetTempo), "{nudge}" }
                Press { class: "step", name: "faster", label: "Faster", onpress: move |_| asking.perform(press::nudge(&shown.peek(), true)), "+" }
            }
            div { class: "row",
                Press { class: "switch", name: "pad", label: "Pad", on: page.pad.on, onpress: move |_| asking.perform(press::pad(&shown.peek())), "Pad" }
                Press { class: "step", name: "pad-down", label: "Pad quieter", onpress: move |_| asking.perform(press::pad_level(&shown.peek(), false)), "−" }
                span { class: "figure", {decibels(page.pad.level_db)} }
                Press { class: "step", name: "pad-up", label: "Pad louder", onpress: move |_| asking.perform(press::pad_level(&shown.peek(), true)), "+" }
            }
            for stem in page.stems.clone() {
                div { key: "{stem.name}", class: "row",
                    Press {
                        class: "switch",
                        name: "stem-{stem.name}",
                        label: if stem.silent { format!("{} is muted in the song", stem.name) } else { stem.name.clone() },
                        on: !stem.muted && !stem.silent,
                        disabled: stem.silent,
                            onpress: {
                            let stem = stem.clone();
                            move |_| if let Some(action) = press::stem(&stem) { asking.perform(action) }
                        },
                        "{stem.name}"
                    }
                    Press { class: "step", name: "quieter-{stem.name}", label: "{stem.name} quieter",
                        onpress: { let stem = stem.clone(); move |_| asking.perform(press::stem_level(&stem, false)) }, "−" }
                    span { class: "figure", {decibels(stem.db)} }
                    Press { class: "step", name: "louder-{stem.name}", label: "{stem.name} louder",
                        onpress: { let stem = stem.clone(); move |_| asking.perform(press::stem_level(&stem, true)) }, "+" }
                }
            }
            if changed {
                Press { class: "row reset", name: "reset-stems", label: "Every stem as the song has it", onpress: move |_| asking.perform(PerformAction::ResetStems), "Stems as the song has them" }
            }
        }
    }
}

/// What the press that calls `kind` is found by: `call-last-time`.
fn called(kind: CallKind) -> String {
    format!("call-{}", kind.words().to_lowercase().replace(' ', "-"))
}

const STOPS: [(StopWhen, &str, &str); 4] = [
    (StopWhen::EndOfBar, "stop-bar", "This bar"),
    (StopWhen::EndOfSection, "stop-section", "This section"),
    (StopWhen::EndOfSong, "stop-song", "This song"),
    (StopWhen::Now, "stop-now", "Hold: now"),
];

/// The moves, in reach of a thumb: what the section does next, the cues,
/// play and how it stops.
#[component]
fn Moves(page: Shown) -> Element {
    let asking: Asking = use_context();
    let mut stopping = use_signal(|| false);
    let mut calling = use_signal(|| false);
    let ask = move |action: PerformAction| asking.perform(action);
    let section = press::in_a_section(&page);
    let moves = section && page.playing;
    let (vamp, play) = (press::vamp(&page), press::play(&page));
    rsx! {
        div { class: "sp-moves",
            if stopping() && page.playing {
                div { class: "sp-keys", "data-performer-stops": "",
                    for (when, name, words) in STOPS {
                        Press { key: "{name}", name, label: "Stop: {words}",
                            onpress: move |down| if let Some(action) = press::stop(when, down) {
                                stopping.set(false);
                                ask(action);
                            },
                            "{words}"
                        }
                    }
                }
            } else if calling() {
                for four in CallKind::PRESETS.chunks(4) {
                    div { key: "{four[0].words()}", class: "sp-keys",
                        for kind in four.iter().copied() {
                            Press { key: "{kind.words()}", name: called(kind), label: "Call to the band: {kind.words()}",
                                onpress: move |_| {
                                    calling.set(false);
                                    asking.ask.call(press::call(kind));
                                },
                                {kind.words()}
                            }
                        }
                    }
                }
                div { class: "sp-keys",
                    Press { name: "call-spoken", label: "Speak calls to the players", on: page.spoken,
                        onpress: { let on = !page.spoken; move |_| asking.ask.call(Ask::Call(CallAction::SetSpoken { on })) }, "Spoken" }
                    Press { name: "call-clear", label: "Take the call off every screen", disabled: !page.called,
                        onpress: move |_| { calling.set(false); asking.ask.call(Ask::Call(CallAction::Clear)) }, "Clear" }
                    Press { name: "call-back", label: "Back to the moves", onpress: move |_| calling.set(false), "Back" }
                }
            } else {
                div { class: "sp-keys",
                    Press { name: "vamp", label: if page.vamping { "On from the vamp" } else { "This section round and round" }, on: page.vamping, disabled: !section, onpress: move |_| ask(vamp.clone()),
                        if page.vamping { "Release" } else { "Vamp" }
                    }
                    Press { name: "repeat", label: "This section once more", disabled: !moves, onpress: move |_| ask(PerformAction::RepeatSection), "Again" }
                    Press { name: "skip", label: "Leave out the next section", disabled: !moves, onpress: move |_| ask(PerformAction::SkipSection), "Skip next" }
                    Press { name: "cancel", label: "Call off what's queued", disabled: page.queued.is_none(), onpress: move |_| ask(PerformAction::CancelQueued), "Cancel" }
                    Press { name: "call", label: "Call something to the band", on: page.called, onpress: move |_| calling.set(true), "Call…" }
                }
            }
            div { class: "sp-keys",
                for cue in page.cues.clone() {
                    Press {
                        key: "{cue.name}",
                        class: "cue",
                        name: "cue-{cue.name}",
                        label: if cue.silent { format!("{} is muted in the song", cue.name) } else { cue.name.to_owned() },
                        on: cue.on,
                        disabled: cue.silent,
                            onpress: {
                            let cue = cue.clone();
                            move |_| if let Some(asked) = press::cue(&cue) { asking.ask.call(asked) }
                        },
                        "{cue.name}"
                    }
                }
                if let Some(play) = play {
                    Press { class: "main", name: "play", label: "Play the set", onpress: move |_| { stopping.set(false); ask(play.clone()) }, "Play" }
                } else {
                    Press { class: "main", name: "stop", label: "Stop the set", on: stopping(), onpress: move |_| stopping.toggle(), if stopping() { "Don't stop" } else { "Stop…" } }
                }
            }
        }
    }
}
