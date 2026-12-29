//! The bars round a page: over it the way back, the song, what the foot is
//! for, the position and the line; under it the song's sections, the
//! transport and the pages.

use std::rc::Rc;

use dioxus::prelude::*;
use progress_view_model::{Song, label, seek_to_fraction, short};
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

use crate::far::Far;
use crate::frame::{Frame, Kept, Mode, Page, Slots};
use crate::icon::{I, Icon};
use crate::mix::{Goes, goes, leaves};
use crate::sheet::{Showing, Under};
use crate::{Touch, heard, play};

/// The page's own margin beside the song's sections, px each side.
const MARGIN: f64 = 10.0;
/// How often a moving position is said, a second.
const SAID: f64 = 20.0;

/// `26.3.89`: the bar, the beat and its hundredths at `seconds`.
pub fn position(tempo: &TempoMap, seconds: f64) -> String {
    tempo.bar_at(Seconds(seconds + play::ON_THE_LINE)).to_string()
}

/// Where a finger let go `through` the song (0 to 1) goes: the bar line
/// nearest, but never the song's end.
pub fn landing(song: &Song, tempo: &TempoMap, through: f64) -> Option<f64> {
    let at = seek_to_fraction(song, through)?;
    let bar = tempo.bar_at(Seconds(at)).bar;
    let line = |bar| {
        let start = BarPosition {
            bar,
            beat: 1,
            fraction: 0.0,
        };
        tempo.seconds_at_bar(start).0
    };
    let (mut before, after) = (line(bar), line(bar + 1));
    if before >= song.end {
        before = line(bar - 1);
    }
    let nearest = if after < song.end && after - at < at - before {
        after
    } else {
        before
    };
    Some(nearest.max(song.start))
}

/// How the line to the song's computer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// The song is this device's own.
    Here,
    Good,
    /// No sound from there yet.
    Waits,
    /// A press is missing to hear it.
    Asks,
    Cut,
}

impl Line {
    fn of(far: Option<&Far>) -> Line {
        match far {
            None => Line::Here,
            Some(far) if far.cut => Line::Cut,
            Some(far) if far.asks => Line::Asks,
            Some(far) if far.heard => Line::Good,
            Some(_) => Line::Waits,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Line::Here => "here",
            Line::Good => "good",
            Line::Waits => "waits",
            Line::Asks => "asks",
            Line::Cut => "cut",
        }
    }
}

#[component]
pub(crate) fn Top(on_back: Callback<()>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let title = use_memo(move || {
        let songs = touch.songs.read();
        songs.get((touch.song)()).map(|song| song.title.clone()).unwrap_or_default()
    });
    let mode = frame.mode();
    let listed = frame.page() == Page::Songs;
    let mut shows = frame.shows;
    rsx! {
        div { class: "st-topbar",
            button { class: "leave", "data-touch": "leave", aria_label: "Back",
                onclick: move |_| {
                    if !frame.out() {
                        frame.leave();
                        on_back.call(());
                    }
                },
                Icon { name: I::Leave, size: 24 }
            }
            button { class: "title", "data-touch": "songs", aria_expanded: "{listed}",
                onclick: move |_| {
                    if !(listed && frame.out()) {
                        frame.over(Page::Songs);
                    }
                },
                "{title}"
            }
            button { class: "st-chip", "data-touch": "mode", aria_label: "Mode: {mode.name()}", aria_haspopup: "menu", onclick: move |_| shows.set(Some(Showing::Menu)),
                span { "{mode.name()}" Icon { name: I::Down, size: 14 } }
            }
            At { shown: frame.has_transport(touch) }
            Sign {}
        }
    }
}

/// The position, pressed to show or hide the transport.
#[component]
fn At(shown: bool) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let at = use_memo(move || {
        let at = (frame.scrub)().unwrap_or_else(|| {
            let at = (touch.playhead)();
            if (touch.playing)() { (at * SAID).floor() / SAID } else { at }
        });
        position(&touch.project.read().tempo, at)
    });
    rsx! {
        button { class: "st-chip at num", "data-touch": "position", aria_label: "Show or hide the transport", aria_pressed: "{shown}",
            onclick: move |_| {
                let kept = *frame.kept.peek();
                // Where it has to be there, there's nothing to hide.
                if shown == kept.transport {
                    frame.keep(Kept { transport: !shown, ..kept });
                }
            },
            span { "{at}" }
        }
    }
}

/// The line to the song's computer; what it is, pressed.
#[component]
fn Sign() -> Element {
    let touch = use_context::<Touch>();
    let mut shows = use_context::<Frame>().shows;
    let far = touch.far.read();
    let line = Line::of(far.as_ref());
    let says = match &*far {
        Some(far) => format!("{}: {}", far.name, far.says),
        None => "On this device".to_owned(),
    };
    rsx! {
        button { class: "sign {line.name()}", "data-touch": "line", "data-touch-line": line.name(), title: "{says}", aria_label: "{says}", onclick: move |_| shows.set(Some(Showing::Line)),
            match line {
                Line::Waits | Line::Asks => rsx! { Icon { name: I::Quiet, size: 20 } },
                _ => rsx! {
                    svg { width: "20", height: "16", view_box: "0 0 20 16", fill: "currentColor",
                        path { d: "M1 10h2v6H1zM7 6h2v10H7zM13 1h2v15h-2z", stroke: "currentColor", stroke_width: "1.5", stroke_linejoin: "round" }
                        if line == Line::Cut { path { d: "M1 1l17 14", stroke: "var(--desk)", stroke_width: "5" } path { d: "M1 1l17 14", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round" } }
                    }
                },
            }
            // A browser lets no sound out before a press: that's all it needs.
            if line == Line::Asks { span { "Tap to hear" } }
        }
    }
}

/// A finger along the song: where it came down, and from where it moves.
#[derive(Clone, Copy, PartialEq)]
struct Drag {
    pointer: i32,
    x: f64,
    /// Along the bar, px.
    from: f64,
    moving: bool,
}

/// Where a finger let go, until the playhead is there: a song on another
/// computer goes on from where it was until that has heard of it.
#[derive(Clone, Copy, PartialEq)]
struct Asked {
    seconds: f64,
    /// By the host's clock, milliseconds.
    until: f64,
}

/// How long the line stands where a finger let go, milliseconds.
const STANDS_MS: f64 = 2_000.0;

/// The song's sections with the playhead: a press goes to a section, a
/// finger along it to a bar.
#[component]
pub(crate) fn Progress(width: f64) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<play::Place>();
    let mut scrub = frame.scrub;
    let mut drag = use_signal(|| None::<Drag>);
    let mut asked = use_signal(|| None::<Asked>);
    use_effect(move || {
        let at = (touch.playhead)();
        let Some(to) = asked() else { return };
        let there = (-0.2..1.0).contains(&(at - to.seconds));
        let cut = touch.far.read().as_ref().is_some_and(|far| far.cut);
        if there || cut || (touch.now_ms)() > to.until {
            asked.set(None);
            scrub.set(None);
        }
    });
    // As wide as it's drawn, once touched: a phone on its side leaves less
    // of the window than `width`, and says so late.
    let mut bar = use_signal(|| None::<Rc<MountedData>>);
    let mut measured = use_signal(|| (0.0, 0.0));
    let room = use_memo(use_reactive!(|width| match measured() {
        (of, room) if of == width => room,
        _ => (width - 2.0 * MARGIN).max(1.0),
    }));
    let measure = move || {
        spawn(async move {
            let Some(bar) = bar.peek().clone() else { return };
            if let Ok(at) = bar.get_client_rect().await
                && at.size.width > 1.0
                && *measured.peek() != (width, at.size.width)
            {
                measured.set((width, at.size.width));
            }
        });
    };
    let through = use_memo(move || {
        let song = place.song.read();
        let at = (frame.scrub)().unwrap_or_else(|| (touch.playhead)());
        (progress_view_model::place(&song, at).through_song * 1000.0).round() / 1000.0
    });
    let on = use_memo(move || {
        let at = (frame.scrub)();
        at.map_or_else(
            || place.now.read().section,
            |at| progress_view_model::current(&place.song.read(), at),
        )
    });
    let mut let_go = move |event: &PointerEvent, up: bool| {
        // Another finger's: this one is still on it.
        if drag.peek().is_none_or(|now| now.pointer != event.pointer_id()) {
            return;
        }
        let Some(was) = drag.write().take() else { return };
        let to = *scrub.peek();
        let cut = touch.far.peek().as_ref().is_some_and(|far| far.cut);
        if !up || !was.moving || cut {
            scrub.set(None);
        }
        if !up {
            return;
        }
        let from = (was.from / *room.peek()).clamp(0.0, 1.0);
        let song = place.song.peek();
        if let Some(seconds) = to.filter(|_| was.moving) {
            play::step(touch, &song, seconds);
            if !cut {
                let until = (touch.now_ms)() + STANDS_MS;
                asked.set(Some(Asked { seconds, until }));
            }
            return;
        }
        // At the bar's very end is on its last section.
        let pressed = seek_to_fraction(&song, from).map(|at| at.min(song.end - play::ON_THE_LINE));
        if let Some(n) = pressed.and_then(|at| progress_view_model::current(&song, at)) {
            play::jump(touch, &song, n);
        } else if let Some(seconds) = landing(&song, &touch.project.peek().tempo, from) {
            play::step(touch, &song, seconds);
        }
    };
    let song = place.song.read();
    let names = names(&song, room());
    rsx! {
        div { class: "st-progress",
            onpointermove: move |event| {
                let Some(now) = *drag.peek() else { return };
                if now.pointer != event.pointer_id() {
                    return;
                }
                let by = event.client_coordinates().x - now.x;
                if !now.moving && goes(by, 0.0) == Goes::Nowhere {
                    return;
                }
                if !now.moving {
                    drag.set(Some(Drag { moving: true, ..now }));
                }
                let to = landing(&place.song.peek(), &touch.project.peek().tempo, (now.from + by) / *room.peek());
                if *scrub.peek() != to {
                    scrub.set(to);
                }
            },
            "data-pointer-capture": "",
            onpointerdown: move |event: PointerEvent| {
                if !*touch.recording.peek() && (drag.peek().is_none() || event.is_primary()) {
                    asked.set(None);
                    scrub.set(None);
                    measure();
                    let from = event.element_coordinates().x - MARGIN;
                    drag.set(Some(Drag { pointer: event.pointer_id(), x: event.client_coordinates().x, from, moving: false }));
                }
            },
            onpointerup: move |event| let_go(&event, true),
            onpointercancel: move |event| let_go(&event, false),
            onpointerleave: move |event| if leaves(&event) { let_go(&event, false) },
            div { class: "st-parts", onmounted: move |event| bar.set(Some(event.data())), "data-touch-progress": "{song.sections.len()}", role: "slider", aria_label: "Through the song", aria_valuetext: "{place.now.read().name}",
                if song.sections.is_empty() { i { class: "none", style: "left:0; width:100%" } }
                for (n, (section, name)) in song.sections.iter().zip(names).enumerate() {
                    i { key: "{n}", class: if on() == Some(n) { "on" }, class: if is_light(&section.colour) { "light" }, "data-touch-progress-section": "{section.name}",
                        style: "--c:{section.colour}; left:{section.from * 100.0}%; width:calc({section.width() * 100.0}% - 2px)",
                        "{name}"
                    }
                }
                b { "data-touch-through": "{through}", style: "left:{through() * 100.0}%" }
            }
            // The finger may leave the bar and still move along the song.
            if drag().is_some() { div { class: "st-over" } }
        }
    }
}

/// Whether dark letters are read better on `colour` (`#rrggbb`) than white.
pub fn is_light(colour: &str) -> bool {
    let part = |at: usize| {
        let part = colour.strip_prefix('#').and_then(|hex| hex.get(at..at + 2));
        let part = part.and_then(|part| u8::from_str_radix(part, 16).ok());
        (f64::from(part.unwrap_or(0)) / 255.0).powf(2.2)
    };
    // As bright as the eye has it; white and dark letters are even at 0.18,
    // white ones are the bar's where either does.
    0.2126 * part(0) + 0.7152 * part(2) + 0.0722 * part(4) > 0.4
}

/// The sections' names on a bar `room` px wide, all of one kind: whole where
/// every one fits, else each in its short form, or none where not even that
/// fits.
pub fn names(song: &Song, room: f64) -> Vec<String> {
    // Its letters are a little wider than the ones `label` counts.
    let room = room / 1.15;
    let whole = song
        .sections
        .iter()
        .all(|section| section.name.is_empty() || label(&section.name, section.width(), room).is_some());
    let name = |section: &progress_view_model::Section| {
        if whole {
            return section.name.clone();
        }
        let brief = short(&section.name);
        label(&brief, section.width(), room).unwrap_or_default().to_owned()
    };
    song.sections.iter().map(name).collect()
}

#[component]
pub(crate) fn Transport() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<play::Place>();
    let playing = (touch.playing)();
    let looping = (touch.looping)();
    let recording = (touch.recording)();
    let kept = (frame.kept)();
    let armed = use_memo(move || crate::record::is_armed(&touch.project.read()));
    rsx! {
        div { class: "st-transport",
            button { "data-touch": "undo", aria_label: "Undo", onclick: move |_| touch.undo.call(true), Icon { name: I::Undo, size: 23 } }
            // A take that runs is seen, and ended, in every mode.
            if let Some(record) = touch.record.filter(|_| recording || frame.mode() == Mode::Record) {
                button { class: "st-rec", "data-touch": "record", aria_label: if recording { "Stop recording" } else { "Record" }, aria_pressed: "{recording}", disabled: !armed() && !recording,
                    onclick: move |_| record.call(()),
                    Icon { name: I::Dot, size: 28 }
                }
            } else {
                button { "data-touch": "loop", aria_label: "Loop this section", aria_pressed: "{looping}",
                    onclick: move |_| {
                        for action in play::loop_press(&place.song.peek(), *touch.playhead.peek(), looping) {
                            touch.run.call(action.into());
                        }
                    },
                    Icon { name: I::Loop, size: 23 }
                }
            }
            button { "data-touch": "back", aria_label: "The section before", disabled: recording,
                onclick: move |_| {
                    let seconds = play::back(&place.song.peek(), *touch.playhead.peek());
                    play::step(touch, &place.song.peek(), seconds);
                },
                Icon { name: I::Back, size: 23 }
            }
            button { class: "play", "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, aria_pressed: "{playing}", onclick: move |_| play::toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 28 }
            }
            button { "data-touch": "forward", aria_label: "The section after", disabled: recording,
                onclick: move |_| {
                    if let Some(seconds) = play::forward(&place.song.peek(), *touch.playhead.peek()) {
                        play::step(touch, &place.song.peek(), seconds);
                    }
                },
                Icon { name: I::Forward, size: 23 }
            }
            button { "data-touch": "progress", aria_label: "Show or hide the song's sections", aria_pressed: "{kept.progress}",
                onclick: move |_| frame.keep(Kept { progress: !kept.progress, ..kept }),
                Icon { name: I::Progress, size: 23 }
            }
        }
    }
}

/// The pages.
#[component]
pub(crate) fn Foot() -> Element {
    let frame = use_context::<Frame>();
    let on = frame.page();
    rsx! {
        nav { class: "st-foot", "data-touch-foot": "",
            for page in (frame.foot)() {
                button { key: "{page.name()}", "data-touch-tab": page.name(), aria_current: if on == page { "page" } else { "false" }, onclick: move |_| frame.go(page),
                    Icon { name: page.icon(), size: 22 }
                    span { "{page.name()}" }
                }
            }
        }
    }
}

/// Under the mode button: the modes with their pages, the pages this mode's
/// foot hasn't, and what else there is.
#[component]
pub(crate) fn Menu(slots: Slots, also: Vec<String>, on_also: Callback<usize>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let mut shows = frame.shows;
    let kept = (frame.kept)();
    let records = (frame.records)();
    let on = frame.mode();
    let foot = (frame.foot)();
    let pages = |mode: Mode| {
        slots
            .foot(mode, records)
            .iter()
            .map(|page| page.name())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let others = [Page::Songs, Page::Chart, Page::Lyrics].into_iter();
    let others: Vec<Page> = others.filter(|page| slots.have(*page, records) && !foot.contains(page)).collect();
    let heard = heard::here(&touch).filter(|_| (frame.compared)());
    rsx! {
        Under { name: "Mode",
            for mode in slots.modes(records) {
                button { key: "{mode.name()}", class: "mode", "data-touch-mode": mode.name(), aria_current: "{mode == on}",
                    onclick: move |_| {
                        frame.keep(Kept { mode, ..kept });
                        shows.set(None);
                    },
                    "{mode.name()}"
                    small { {pages(mode)} }
                }
            }
            hr {}
            if let Some(heard) = heard { heard::Switch { heard } }
            for page in others {
                button { key: "{page.name()}", "data-touch-menu": page.name(), onclick: move |_| frame.go(page), "{page.name()}" }
            }
            button { "data-touch-menu": "Redo",
                onclick: move |_| {
                    shows.set(None);
                    touch.undo.call(false);
                },
                "Redo"
            }
            for (n, name) in also.into_iter().enumerate() {
                button { key: "{name}", "data-touch-menu": "{name}",
                    onclick: move |_| {
                        shows.set(None);
                        on_also.call(n);
                    },
                    "{name}"
                }
            }
        }
    }
}

/// Under the line's sign: the computer that plays the song, and what the
/// host has to say of it.
#[component]
pub(crate) fn LineBox(extra: Option<Element>) -> Element {
    let touch = use_context::<Touch>();
    let far = touch.far.read();
    rsx! {
        Under { name: "Connection", wide: true,
            match extra {
                Some(extra) => rsx! { div { class: "st-extra", {extra} } },
                None => rsx! {
                    p { class: "st-none",
                        match &*far {
                            Some(far) => rsx! { "{far.name}: {far.says}" },
                            None => rsx! { "On this device" },
                        }
                    }
                },
            }
        }
    }
}
