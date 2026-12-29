//! The bars round a page: over it the way back, the song, what the foot is
//! for, the position and the line; under it the song's sections, the
//! transport and the pages.

use std::rc::Rc;

use dioxus::prelude::*;
use progress_view_model::{Song, seek_to_fraction, short};
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

use crate::far::Far;
use crate::frame::{Frame, Kept, Mode, Page, Slots};
use crate::icon::{I, Icon};
use crate::mix::{Goes, goes, leaves};
use crate::sheet::{Showing, Under};
use crate::{Touch, heard, play};

/// The page's own margin beside the song's sections, px each side.
const MARGIN: f64 = 16.0;
/// Between two sections, px.
const GAP: f64 = 3.0;
/// A letter of a section's name, px, and what's free between two names.
const LETTER: f64 = 6.4;
const APART: f64 = 4.0;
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
    Weak,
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
            // Half a second is a beat at 120 bpm. The sound still comes,
            // but a change made now will be heard a beat or more later.
            Some(far) if far.heard && far.delay_ms.is_some_and(|ms| ms >= 500) => Line::Weak,
            Some(far) if far.heard => Line::Good,
            Some(_) => Line::Waits,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Line::Here => "here",
            Line::Good => "good",
            Line::Weak => "weak",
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
    let title = use_memo(move || touch.open_song().title);
    let mode = frame.mode().name();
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
                span { Icon { name: I::Leave, size: 24 } }
            }
            button { class: "title", "data-touch": "songs", aria_expanded: "{listed}",
                onclick: move |_| {
                    if !(listed && frame.out()) {
                        frame.over(Page::Songs);
                    }
                },
                "{title}"
            }
            div { class: "st-capsule",
                button { class: "for", "data-touch": "mode", aria_label: "Mode: {mode}", aria_haspopup: "menu", onclick: move |_| shows.set(Some(Showing::Menu)), "{mode}" }
                At {}
                Sign {}
            }
        }
    }
}

/// The position, pressed to show or hide the transport.
#[component]
fn At() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let shown = frame.has_transport(touch);
    let at = use_memo(move || {
        let at = frame.scrub().unwrap_or_else(|| {
            let at = (touch.playhead)();
            if (touch.playing)() { (at * SAID).floor() / SAID } else { at }
        });
        position(&touch.project.read().tempo, at)
    });
    rsx! {
        button { class: "at num", "data-touch": "position", aria_label: "Show or hide the transport", aria_pressed: "{shown}",
            onclick: move |_| {
                let kept = *frame.kept.peek();
                // Where it has to be there, there's nothing to hide.
                if shown == kept.transport {
                    frame.keep(Kept { transport: !shown, ..kept });
                }
            },
            "{at}"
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
                        rect { x: "0", y: "9.5", width: "4", height: "6", rx: "1.5" }
                        rect { x: "6", y: "5.5", width: "4", height: "10", rx: "1.5" }
                        if line != Line::Weak { rect { x: "12", y: ".5", width: "4", height: "15", rx: "1.5" } }
                        if line == Line::Cut { path { d: "M0 1l16 14", stroke: "#26292f", stroke_width: "5" } path { d: "M0 1l16 14", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round" } }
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

/// Where the song was sent, until the playhead is there: one on another
/// computer goes on from where it was until that has heard of it.
#[derive(Clone, Copy, PartialEq)]
struct Asked {
    seconds: f64,
    /// By the host's clock, milliseconds.
    until: f64,
}

/// How long the line stands where the song was sent, milliseconds.
const STANDS_MS: f64 = 2_000.0;

/// The song sent to these seconds ([`Frame::seek`]); `scrub` is there until
/// the playhead is.
pub(crate) fn use_seek(mut scrub: Signal<Option<f64>>) -> Callback<f64> {
    let touch = use_context::<Touch>();
    let mut asked = use_signal(|| None::<Asked>);
    let cut = move || touch.far.read().as_ref().is_some_and(|far| far.cut);
    use_effect(move || {
        let Some(to) = asked() else { return };
        // Looked at again as the song goes on, or while it only sounds.
        let there = (-0.2..1.0).contains(&((touch.playhead)() - to.seconds));
        let _ = touch.levels.read();
        if there || cut() || (touch.now_ms)() > to.until {
            asked.set(None);
            // A finger may have it elsewhere by now.
            if *scrub.peek() == Some(to.seconds) {
                scrub.set(None);
            }
        }
    });
    use_callback(move |seconds| {
        if *touch.recording.peek() {
            return;
        }
        play::step(touch, &progress_view_model::song(&touch.project.peek()), seconds);
        let held = !touch.far.peek().as_ref().is_some_and(|far| far.cut);
        scrub.set(held.then_some(seconds));
        asked.set(held.then(|| Asked {
            seconds,
            until: (touch.now_ms)() + STANDS_MS,
        }));
    })
}

/// The song's sections, each its name over a line that fills as it plays: a
/// press goes to a section, a finger along it to a bar.
#[component]
pub(crate) fn Progress(width: f64) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<play::Place>();
    let mut scrub = frame.scrub;
    let mut drag = use_signal(|| None::<Drag>);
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
    let through =
        use_memo(move || (progress_view_model::place(&place.song.read(), frame.at(touch)).through_song * 1000.0).round() / 1000.0);
    // The first section not all played yet, and the one now.
    let on = use_memo(move || {
        let (song, at) = (place.song.read(), frame.at(touch));
        let left = song.sections.iter().position(|section| section.end > at + play::ON_THE_LINE);
        (left.unwrap_or(song.sections.len()), progress_view_model::current(&song, at))
    });
    let mut let_go = move |event: &PointerEvent, up: bool| {
        // Another finger's: this one is still on it.
        if drag.peek().is_none_or(|now| now.pointer != event.pointer_id()) {
            return;
        }
        let Some(was) = drag.write().take() else { return };
        let to = scrub.write().take();
        if !up {
            return;
        }
        if was.moving {
            if let Some(seconds) = to {
                frame.seek(seconds);
            }
            return;
        }
        let from = (was.from / *room.peek()).clamp(0.0, 1.0);
        let song = place.song.peek();
        // At the bar's very end is on its last section.
        let pressed = seek_to_fraction(&song, from).map(|at| at.min(song.end - play::ON_THE_LINE));
        let section = pressed.and_then(|at| progress_view_model::current(&song, at));
        let start = section.map(|n| song.sections[n].start);
        if let Some(seconds) = start.or_else(|| landing(&song, &touch.project.peek().tempo, from)) {
            frame.seek(seconds);
        }
    };
    let song = place.song.read();
    let names = names(&song, room());
    let last = song.sections.len().wrapping_sub(1);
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
                    scrub.set(None);
                    measure();
                    let from = event.element_coordinates().x - MARGIN;
                    drag.set(Some(Drag { pointer: event.pointer_id(), x: event.client_coordinates().x, from, moving: false }));
                }
            },
            onpointerup: move |event| let_go(&event, true),
            onpointercancel: move |event| let_go(&event, false),
            onpointerleave: move |event| if leaves(&event) { let_go(&event, false) },
            div { class: "st-parts", onmounted: move |event| bar.set(Some(event.data())), "data-touch-progress": "{song.sections.len()}", "data-touch-through": "{through}", role: "slider", aria_label: "Through the song", aria_valuetext: "{place.now.read().name}",
                if song.sections.is_empty() { i { class: "on", style: "left:0; width:100%", Played { through } } }
                for (n, (section, name)) in song.sections.iter().zip(names).enumerate() {
                    i { key: "{n}", class: if n < on().0 { "past" }, class: if on().1 == Some(n) { "on" }, class: if n == last { "end" }, "data-touch-progress-section": "{section.name}",
                        style: "left:calc((100% + {GAP}px) * {section.from}); width:calc((100% + {GAP}px) * {section.width()} - {GAP}px)",
                        span { "{name}" }
                        if on().1 == Some(n) { Played { through: place.through } }
                    }
                }
            }
            // The finger may leave the bar and still move along the song.
            if drag().is_some() { div { class: "st-over" } }
        }
    }
}

/// As much of a section's line as is played.
#[component]
fn Played(through: Memo<f64>) -> Element {
    rsx! { u { "data-touch-played": "", style: "width:{through() * 100.0}%" } }
}

/// The sections' names on a bar `room` px wide, all of one kind: whole where
/// every one fits, else each in its short form, or none where not even that
/// fits. The last one ends with the bar, over the end of the one before.
pub fn names(song: &Song, room: f64) -> Vec<String> {
    let needs = |name: &str| name.chars().count() as f64 * LETTER + APART;
    let sections = &song.sections;
    if sections.iter().all(|section| needs(&section.name) <= section.width() * room) {
        return sections.iter().map(|section| section.name.clone()).collect();
    }
    let brief: Vec<String> = sections.iter().map(|section| short(&section.name)).collect();
    let ends = sections.len().saturating_sub(1);
    let fits = |n: usize| {
        let own = sections[n].width() * room;
        let free = if n == ends && n > 0 {
            sections[n - 1].width() * room - needs(&brief[n - 1])
        } else {
            0.0
        };
        needs(&brief[n]) <= own + free.max(0.0)
    };
    let shown = |n: usize| if fits(n) { brief[n].clone() } else { String::new() };
    (0..sections.len()).map(shown).collect()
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
            button { "data-touch": "undo", aria_label: "Undo", onclick: move |_| touch.undo.call(true), Icon { name: I::Undo, size: 20 } }
            button { "data-touch": "redo", aria_label: "Redo", onclick: move |_| touch.undo.call(false), Icon { name: I::Redo, size: 20 } }
            button { class: "main", "data-touch": "back", aria_label: "The section before", disabled: recording,
                onclick: move |_| frame.seek(play::back(&place.song.peek(), frame.peek_at(touch))),
                Icon { name: I::Back, size: 28 }
            }
            button { class: "main play", "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, aria_pressed: "{playing}", onclick: move |_| play::toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 38 }
            }
            button { class: "main", "data-touch": "forward", aria_label: "The section after", disabled: recording,
                onclick: move |_| {
                    if let Some(seconds) = play::forward(&place.song.peek(), frame.peek_at(touch)) {
                        frame.seek(seconds);
                    }
                },
                Icon { name: I::Forward, size: 28 }
            }
            if let Some(record) = touch.record.filter(|_| recording || frame.mode() == Mode::Record) {
                button { class: "st-rec", "data-touch": "record", aria_label: if recording { "Stop recording" } else { "Record" }, aria_pressed: "{recording}", disabled: !armed() && !recording,
                    onclick: move |_| record.call(()),
                    Icon { name: I::Dot, size: 26 }
                }
            } else {
                button { "data-touch": "loop", aria_label: "Loop this section", aria_pressed: "{looping}",
                    onclick: move |_| {
                        for action in play::loop_press(&place.song.peek(), frame.peek_at(touch), looping) {
                            touch.run.call(action.into());
                        }
                    },
                    Icon { name: I::Loop, size: 20 }
                }
            }
            button { "data-touch": "progress", aria_label: "Show or hide the song's sections", aria_pressed: "{kept.progress}",
                onclick: move |_| frame.keep(Kept { progress: !kept.progress, ..kept }),
                Icon { name: I::Progress, size: 20 }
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
                    Icon { name: page.icon(), size: 23 }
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
