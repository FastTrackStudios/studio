//! The song progress bar a performer watches: old Studio's
//! `SongProgressBar` over its `SectionProgressBar` (`kit/transport-ui`
//! `progress.rs`, `kit/studio-ui/src/components/section_progress.rs` at
//! `6985ad98f`), drawn as they were, from `progress-view-model` instead of
//! `studio-proto` and `daw`.
//!
//! [`ProgressBar`] takes the project and the playhead as signals and
//! derives, in memos, one value per thing drawn, each of which changes only
//! when what it shows does:
//!
//! | Memo | Changes when | Re-renders |
//! |---|---|---|
//! | the song | the project's sections, length or tempo change | the song bar ([`Renders::bar`]) |
//! | how far through the song | the playhead moves | the song bar's dark overlay, a leaf ([`Renders::song_fill`]) |
//! | the heading | the section changes | the line over the section bar ([`Renders::heading`]) |
//! | the strip | the section changes | the section bar's bars ([`Renders::strip`]) |
//! | how far through the section | the playhead moves | the section bar's fill, a leaf ([`Renders::section_fill`]) |
//!
//! So while a song plays, two leaves re-render a frame, and a section
//! change re-renders the heading and the strip once.
//!
//! **What moved, and why.** Old Studio filled each bar of the section bar
//! separately, so every bar's cell redrew every frame; here one fill sits
//! under the bar lines, which draws the same picture. The cards are drawn
//! with inline styles where old Studio used Tailwind classes, since the
//! app's window has no Tailwind sheet for them. Old Studio's comment
//! markers, loop overlay, queued-target pulse and the share-link island's
//! song key have no source in the rewrite's contracts yet and aren't drawn.
//!
//! **The theme**: the theme kit's tokens (`--color-secondary`,
//! `--color-accent`, `--color-accent-foreground`, `--color-border`, from
//! `features/ui/kit/theme`'s stylesheet) with old Studio's colours as the
//! fallbacks, so a host that installs the theme recolours the bar and one
//! that doesn't draws old Studio's. The section colours are the regions'.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use progress_view_model::{
    BAR_PIXELS, Card, CardKind, Heading, Song, Strip, heading, label, place, seek_to_bar, seek_to_fraction, seek_to_section, short, song,
    strip,
};
use project::ProjectState;

/// The song bar's height unless given: old Studio's `5rem`.
pub const BAR_HEIGHT: &str = "5rem";
/// The section bar's: old Studio's `1rem`.
pub const STRIP_HEIGHT: &str = "1rem";
/// The colours the bar draws with, from the window's look
/// (`progress.*`, and the chrome for the cards).
#[derive(Clone, PartialEq)]
struct Ink {
    /// Where no section covers the bar.
    ground: String,
    /// A tempo or meter card.
    card: String,
    /// The lines between sections, bars and phrases, and the cards' lines,
    /// at `alpha`.
    marker: ::theme::Color,
    /// A section's name on it.
    name: String,
    /// What's still to play, laid over it.
    unplayed: String,
    /// The section after this one, named.
    next: String,
    /// A section with no colour of its own.
    section: String,
    /// Where the playhead is in no section.
    none: String,
}

fn use_ink() -> Ink {
    let look = ::theme::current::use_look();
    let (chrome, bar) = (&look.chrome, &look.progress);
    Ink {
        ground: bar.ground.css(),
        card: format!(
            "background-color: {}; color: {}; border: 1px solid {};",
            chrome.surface_raised.css(),
            chrome.text_bright.css(),
            chrome.border_strong.css()
        ),
        marker: bar.marker,
        name: bar.ink.css(),
        unplayed: chrome.surface_deep.alpha(0.6).css(),
        next: chrome.text_dim.css(),
        section: bar.section.css(),
        none: bar.ground.css(),
    }
}

impl Ink {
    /// A section's colour as the model gives it, the look's where the model
    /// says it has none.
    fn of(&self, colour: &str) -> String {
        match colour {
            progress_view_model::NO_COLOUR => self.section.clone(),
            progress_view_model::NO_SECTION_COLOUR => self.none.clone(),
            own => own.to_owned(),
        }
    }

    fn line(&self, alpha: f32) -> String {
        self.marker.alpha(alpha).css()
    }
}

/// How often each part of the bar has rendered. Not reactive state:
/// counting a render mustn't cause one. A host that wants the counts
/// provides an `Rc<Renders>` as context; without one nothing is counted.
#[derive(Debug, Default)]
pub struct Renders {
    pub bar: Cell<u32>,
    pub song_fill: Cell<u32>,
    pub heading: Cell<u32>,
    pub strip: Cell<u32>,
    pub section_fill: Cell<u32>,
}

impl Renders {
    /// Every count, by name.
    pub fn all(&self) -> [(&'static str, u32); 5] {
        [
            ("progress bar", self.bar.get()),
            ("progress fill", self.song_fill.get()),
            ("section heading", self.heading.get()),
            ("section bar", self.strip.get()),
            ("section fill", self.section_fill.get()),
        ]
    }
}

/// Count one render of `part`, when the host is counting.
fn count(part: impl Fn(&Renders) -> &Cell<u32>) {
    if let Some(renders) = try_consume_context::<Rc<Renders>>() {
        let cell = part(&renders);
        cell.set(cell.get() + 1);
    }
}

/// The song bar over the section bar. A tap on a section, or on a bar of
/// the section bar, calls `on_seek` with where it starts, in seconds; a
/// drag along the song bar shows where it's going and, let go, calls it
/// with that place.
#[component]
pub fn ProgressBar(
    project: ReadSignal<ProjectState>,
    /// Where the playhead is, in seconds.
    playhead: ReadSignal<f32>,
    on_seek: Callback<f64>,
    /// The song bar's height as CSS ([`BAR_HEIGHT`] unless given).
    #[props(default)]
    height: Option<String>,
    /// The song bar alone: no tempo or meter cards, no section line or
    /// section bar (a thin band over the window's work).
    #[props(default)]
    compact: bool,
    /// The song bar's width as the window lays it out, px, until it's
    /// measured: what a section's name is judged on first (none: old
    /// Studio's 1,200, which let a phone's narrow sections name themselves).
    #[props(default)]
    expected_width: Option<f64>,
    /// Snap a scrub fraction to a song position in seconds (for example a bar line).
    #[props(default)]
    snap: Option<Callback<f64, Option<f64>>>,
    /// Preview a drag without committing seeks. None clears the preview.
    #[props(default)]
    on_preview: Option<Callback<Option<f64>>>,
    /// Show the project's comment positions, as in Review.
    #[props(default)]
    comments: bool,
    #[props(default)] disabled: bool,
) -> Element {
    // Read only in memos, never here: this body reads no signal, so
    // nothing re-renders it.
    let song = use_memo(move || song(&project.read()));
    let at = use_memo(move || place(&song.read(), f64::from(playhead())));
    let song_fill = use_memo(move || at().through_song);
    let section = use_memo(move || at().section);
    let section_fill = use_memo(move || at().through_section);
    let heading = use_memo(move || heading(&song.read(), f64::from(playhead())));
    let strip = use_memo(move || strip(&song.read(), section()));
    let marks = use_memo(use_reactive!(|comments| {
        if !comments {
            return Vec::new();
        }
        project
            .read()
            .comments
            .all()
            .iter()
            .filter(|comment| !comment.is_reply())
            .map(|comment| comment.at.seconds)
            .collect::<Vec<_>>()
    }));
    let height = height.unwrap_or_else(|| BAR_HEIGHT.to_owned());
    if compact {
        return rsx! {
            div { style: "display: flex; flex-direction: column; width: 100%; box-sizing: border-box;",
                SongBar { song, fill: song_fill, on_seek, height, cards: false, expected_width, marks, snap, on_preview, disabled }
                SectionNow { section }
            }
        };
    }
    rsx! {
        div {
            // Room over the bar for the meter cards (old Studio hung them
            // 4.25rem over it).
            style: "display: flex; flex-direction: column; width: 100%; gap: 0.5rem; padding-top: 4.5rem; box-sizing: border-box;",
            SongBar { song, fill: song_fill, on_seek, height, cards: true, expected_width, marks, snap, on_preview, disabled }
            SectionHeading { heading }
            SectionBar { song, section, strip, fill: section_fill, on_seek }
            SectionNow { section }
        }
    }
}

/// The section the playhead is in, as a mark a test or a script reads
/// (`data-progress-now`, its index; empty in none): a leaf, so a section
/// change re-renders it alone.
#[component]
fn SectionNow(section: ReadSignal<Option<usize>>) -> Element {
    let now = section().map(|index| index.to_string()).unwrap_or_default();
    rsx! { div { style: "width: 1px; height: 1px; opacity: 0; pointer-events: none;", "data-progress-now": "{now}" } }
}

/// The song bar: its sections in their colours, named where the name fits,
/// the tempo and meter cards, and the dark overlay over what's still to
/// play (its own leaf).
#[component]
fn SongBar(
    song: ReadSignal<Song>,
    fill: ReadSignal<f64>,
    on_seek: Callback<f64>,
    height: String,
    cards: bool,
    expected_width: Option<f64>,
    marks: ReadSignal<Vec<f64>>,
    snap: Option<Callback<f64, Option<f64>>>,
    on_preview: Option<Callback<Option<f64>>>,
    disabled: bool,
) -> Element {
    count(|renders| &renders.bar);
    let ink = use_ink();
    // A drag: the bar's box (measured when it's laid out and as a drag
    // starts), where the finger is across it, and whether it moved enough
    // to be a drag (then the tap that ends it isn't a section's).
    let mut mounted = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut bar = use_signal(|| None::<(f64, f64)>);
    let mut drag = use_signal(|| None::<Drag>);
    let mut dragged = use_signal(|| false);
    // Whether a press scrubs: the value controls' mouse map's (`progress.scrub`).
    let values = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    let measure = move || {
        if let Some(node) = mounted.peek().clone() {
            spawn(async move {
                if let Ok(rect) = node.get_client_rect().await
                    && rect.size.width > 0.0
                {
                    bar.set(Some((rect.origin.x, rect.size.width)));
                }
            });
        }
    };
    let across = move |x: f64| (*bar.peek()).map(|(left, width)| ((x - left) / width).clamp(0.0, 1.0));
    let shown = use_memo(move || drag().and_then(|drag| drag.moved.then_some(drag.at)).unwrap_or_else(&*fill));
    let landing = move |fraction| match snap {
        Some(snap) => snap.call(fraction),
        None => seek_to_fraction(&song.peek(), fraction),
    };
    let preview = move |at| {
        if let Some(show) = on_preview {
            show.call(at);
        }
    };
    let song_now = song;
    let song = song.read();
    let percent = |fraction: f64| fraction * 100.0;
    // Where the meter cards' lines reach up to: 0.75rem over the bar, the
    // cards over that (old Studio's `line_end_rem` and `sm` card height).
    let meter_line = format!("calc({height} + 0.75rem)");
    rsx! {
        div {
            style: "position: relative; display: flex; flex-direction: column; align-items: center; \
                    justify-content: center; width: 100%; height: {height};",
            "data-progress-song": "",
            "data-pointer-capture": "",
            onresize: move |_| measure(),
            "data-mouse-place": "{value_drag::Place::ProgressScrub.name()}",
            onmounted: move |event: MountedEvent| {
                mounted.set(Some(event.data()));
                measure();
            },
            onpointerdown: move |event: PointerEvent| {
                if disabled || !event.is_primary() {
                    return;
                }
                dragged.set(false);
                preview(None);
                let modifiers = event.modifiers();
                let held = value_drag::Held { ctrl: modifiers.ctrl() || modifiers.meta(), shift: modifiers.shift(), alt: modifiers.alt() };
                if values.drag(value_drag::Place::ProgressScrub, held).is_none() {
                    return;
                }
                measure();
                let x = event.client_coordinates().x;
                drag.set(Some(Drag { pointer: event.pointer_id(), from: x, at: across(x).unwrap_or(0.0), moved: false }));
            },
            onpointermove: move |event: PointerEvent| {
                let Some(was) = drag.peek().filter(|was| was.pointer == event.pointer_id()) else { return };
                let x = event.client_coordinates().x;
                let moved = was.moved || (x - was.from).abs() > DRAG_AFTER;
                if let Some(at) = across(x) {
                    if moved && !disabled {
                        preview(landing(at));
                    }
                    drag.set(Some(Drag { at, moved, ..was }));
                }
            },
            onpointerup: move |event: PointerEvent| {
                if drag.peek().is_none_or(|was| was.pointer != event.pointer_id()) {
                    return;
                }
                let Some(was) = drag.take() else { return };
                preview(None);
                if disabled {
                    return;
                }
                let x = event.client_coordinates().x;
                if was.moved || (x - was.from).abs() > DRAG_AFTER {
                    dragged.set(true);
                    if let Some(at) = across(x).and_then(landing) {
                        on_seek.call(at);
                    }
                } else if !cards && let Some(fraction) = across(was.from) {
                    // Pointer capture keeps the finger on the bar even off its edge.
                    let start = song_now.peek().sections.iter().rev()
                        .find(|part| part.from <= fraction && (fraction < part.to || fraction == 1. && part.to == 1.))
                        .map(|part| part.start);
                    if let Some(seconds) = start.or_else(|| landing(fraction)) {
                        on_seek.call(seconds);
                    }
                }
            },
            onpointercancel: move |event| {
                if drag.peek().is_some_and(|was| was.pointer == event.pointer_id()) {
                    drag.set(None);
                    preview(None);
                }
            },
            if !cards {
                // A press in the phone's side padding belongs to the nearest end.
                div { style: "position:absolute; inset:0 -8px; touch-action:none;" }
            }
            for (index, card) in song.cards.iter().enumerate().filter(|_| cards) {
                CardMark { key: "card-{index}", card: card.clone(), height: height.clone(), meter_line: meter_line.clone(), ink: ink.clone() }
            }
            div {
                style: "position: relative; width: 100%; height: {height}; overflow: hidden; \
                        border-radius: 0.5rem; background-color: {ink.ground}; touch-action: none;",

                // The sections, as background layers.
                for (index, section) in song.sections.iter().enumerate() {
                    div {
                        key: "section-{index}",
                        style: "position: absolute; top: 0; height: 100%; z-index: 0; cursor: pointer; \
                                left: {percent(section.from)}%; width: {percent(section.width())}%;",
                        // Hover names it even where the span is too narrow to.
                        title: "{section.name}",
                        "data-progress-section": "{index}",
                        onclick: {
                            let song = song.clone();
                            move |_| {
                                // The end of a drag: it seeked already.
                                if disabled || !cards || dragged.replace(false) {
                                    return;
                                }
                                if let Some(at) = seek_to_section(&song, index) {
                                    on_seek.call(at);
                                }
                            }
                        },
                        div {
                            style: "position: absolute; top: 0; left: 0; right: 0; bottom: 0; background-color: {ink.of(&section.colour)};",
                        }
                    }
                }
                // The lines between sections.
                for (index, section) in song.sections.iter().enumerate().filter(|(_, section)| section.from > 0.0) {
                    div {
                        key: "boundary-{index}",
                        style: "position: absolute; pointer-events: none; z-index: 20; left: {percent(section.from)}%; \
                                width: 1px; top: 0; bottom: 0; background-color: {ink.line(0.15)};",
                    }
                }
                Unplayed { fill: shown, colour: ink.unplayed.clone() }
                for (index, seconds) in marks.read().iter().enumerate() {
                    div {
                        key: "comment-{index}",
                        "data-progress-comment": "{seconds}",
                        style: "position:absolute; pointer-events:none; z-index:25; top:1px; left:{percent(place(&song, *seconds).through_song)}%; width:5px; height:5px; border-radius:50%; background:{ink.name};",
                    }
                }
                // The names, over everything: judged on the bar as wide as it's laid out.
                for (index, section) in song.sections.iter().enumerate() {
                    if let Some(name) = label(&short(&section.name), section.width(), bar().map_or(expected_width.unwrap_or(BAR_PIXELS), |(_, wide)| wide)).map(str::to_owned) {
                        div {
                            key: "name-{index}",
                            style: "position: absolute; top: 0; height: 100%; pointer-events: none; z-index: 30; overflow: hidden; \
                                    left: {percent(section.from)}%; width: {percent(section.width())}%;",
                            div {
                                style: "position: absolute; top: 0; left: 0; right: 0; bottom: 0; display: flex; \
                                        flex-direction: column; align-items: center; justify-content: center; \
                                        overflow: hidden; text-shadow: 0 1px 2px rgba(0, 0, 0, 0.5);",
                                span {
                                    style: "font-size: 12px; font-weight: 500; color: {ink.name}; white-space: nowrap; max-width: 100%;",
                                    "{name}"
                                }
                            }
                        }
                    }
                }
            }
            if !cards && drag().is_some() {
                div { style: "position:fixed; inset:0; z-index:40; touch-action:none;" }
            }
        }
    }
}

/// How far a finger moves along the song bar, px, before it's a drag (a
/// tap on a section is a jump to its start).
const DRAG_AFTER: f64 = 6.0;

/// A drag along the song bar: where it began (px), where it is (0 to 1
/// across), and whether it's moved enough to be one.
#[derive(Clone, Copy, PartialEq)]
struct Drag {
    pointer: i32,
    from: f64,
    at: f64,
    moved: bool,
}

/// The dark overlay over what's still to play: the one part of the song
/// bar that moves.
#[component]
fn Unplayed(fill: ReadSignal<f64>, colour: String) -> Element {
    count(|renders| &renders.song_fill);
    let played = (fill() * 100.0).clamp(0.0, 100.0);
    let left = 100.0 - played;
    rsx! {
        div {
            "data-progress-through": "{fill()}",
            style: "position: absolute; top: 0; height: 100%; z-index: 10; pointer-events: none; left: {played}%; width: {left}%; \
                    background-color: {colour}; border-top-right-radius: 0.5rem; border-bottom-right-radius: 0.5rem;",
        }
    }
}

/// A tempo card under the bar, or a meter card over it as a fraction, with
/// its line (old Studio's `TempoCard` and `TimeSignatureCard`).
#[component]
fn CardMark(card: Card, height: String, meter_line: String, ink: Ink) -> Element {
    let (colours, line) = (ink.card.clone(), ink.line(0.7));
    let at = card.at * 100.0;
    // The first card, at the very start, hangs right of its place.
    let (transform, align) = if card.at < 0.005 {
        ("", "left")
    } else {
        ("transform: translateX(-50%);", "center")
    };
    match card.kind {
        CardKind::Tempo => rsx! {
            div {
                style: "position: absolute; pointer-events: none; left: {at}%; {transform} top: calc(100% + 0.5rem);",
                div {
                    style: "font-size: 12px; line-height: 16px; font-weight: 500; text-align: {align}; white-space: nowrap; \
                            padding: 4px 4px; border-radius: 4px; {colours}",
                    "{card.label}"
                }
            }
            if card.at >= 0.005 {
                div {
                    style: "position: absolute; pointer-events: none; z-index: 50; left: {at}%; width: 1px; top: {height}; \
                            height: 2rem; background-color: {line}; transform: translateX(-50%);",
                }
            }
        },
        CardKind::Meter => {
            let (top, bottom) = card.label.split_once('/').unwrap_or((card.label.as_str(), ""));
            rsx! {
                div {
                    style: "position: absolute; pointer-events: none; left: {at}%; transform: translateX(-50%); top: -4.25rem;",
                    div {
                        style: "font-size: 12px; line-height: 16px; font-weight: 500; text-align: center; white-space: nowrap; \
                                padding: 2px 4px; border-radius: 4px; {colours}",
                        div {
                            style: "display: flex; flex-direction: column; align-items: center; line-height: 1.25;",
                            span { "{top}" }
                            span { style: "border-top: 1px solid currentColor; width: 100%; margin: 2px 0;" }
                            span { "{bottom}" }
                        }
                    }
                }
                if card.at >= 0.005 {
                    div {
                        style: "position: absolute; pointer-events: none; z-index: 50; left: {at}%; width: 1px; bottom: 0; \
                                height: {meter_line}; background-color: {line}; transform: translateX(-50%);",
                    }
                }
            }
        }
    }
}

/// The section the playhead is in, in its colour, and the one after it.
#[component]
fn SectionHeading(heading: ReadSignal<Heading>) -> Element {
    count(|renders| &renders.heading);
    let ink = use_ink();
    let Heading { current, colour, next } = heading();
    let colour = ink.of(&colour);
    let (current, current_shown) = match current {
        Some(name) => (name, "inline"),
        None => (String::new(), "none"),
    };
    let (next, next_shown) = match next {
        Some(name) => (name, "inline"),
        None => (String::new(), "none"),
    };
    // Every property in every state: Dioxus doesn't clear one that drops out.
    rsx! {
        div {
            style: "display: flex; align-items: baseline; justify-content: space-between; gap: 1rem; \
                    margin-top: 2.25rem; font-size: 12px; line-height: 16px; white-space: nowrap;",
            span {
                style: "display: {current_shown}; font-weight: 600; color: {colour};",
                "{current}"
            }
            span {
                style: "display: {next_shown}; margin-left: auto; color: {ink.next};",
                "next: {next}"
            }
        }
    }
}

/// The section bar: the current section's bars in its colour, a heavier
/// line after every four, and its fill (its own leaf). A tap on a bar
/// seeks to it.
#[component]
fn SectionBar(
    song: ReadSignal<Song>,
    section: ReadSignal<Option<usize>>,
    strip: ReadSignal<Strip>,
    fill: ReadSignal<f64>,
    on_seek: Callback<f64>,
) -> Element {
    count(|renders| &renders.strip);
    let ink = use_ink();
    let Strip { colour, bars, phrases } = strip();
    let colour = ink.of(&colour);
    let percent = |fraction: f64| fraction * 100.0;
    let cells: Vec<(usize, f64, f64)> = bars
        .iter()
        .enumerate()
        .map(|(index, from)| (index, *from, bars.get(index + 1).copied().unwrap_or(1.0) - from))
        .collect();
    rsx! {
        div {
            style: "position: relative; width: 100%; height: {STRIP_HEIGHT}; border-radius: 0.5rem; overflow: hidden; \
                    background-color: {ink.ground};",
            div {
                style: "position: absolute; top: 0; left: 0; right: 0; bottom: 0; background-color: {colour}; opacity: 0.3;",
            }
            Played { fill, colour: colour.clone() }
            // Each bar, to tap.
            for (index, from, width) in cells {
                div {
                    key: "bar-{index}",
                    style: "position: absolute; top: 0; height: 100%; z-index: 10; cursor: pointer; left: {percent(from)}%; width: {percent(width)}%;",
                    onclick: move |_| {
                        // The reads end before the seek: one held over a
                        // write of the same signal panics (an abort on a phone).
                        let at = section.peek().and_then(|section| seek_to_bar(&song.peek(), section, index));
                        if let Some(at) = at {
                            on_seek.call(at);
                        }
                    },
                }
            }
            for (index, from) in bars.iter().enumerate().filter(|(_, from)| **from > 0.0) {
                div {
                    key: "bar-line-{index}",
                    style: "position: absolute; pointer-events: none; z-index: 30; left: {percent(*from)}%; width: 1px; top: 0; bottom: 0; \
                            background-color: {ink.line(0.3)}; transform: translateX(-50%);",
                }
            }
            for (index, at) in phrases.iter().enumerate() {
                div {
                    key: "phrase-{index}",
                    style: "position: absolute; pointer-events: none; z-index: 40; left: {percent(*at)}%; width: 2px; top: -0.25rem; \
                            bottom: -0.25rem; background-color: {ink.line(0.6)}; transform: translateX(-50%);",
                }
            }
        }
    }
}

/// How much of the section has played, in its colour: the one part of the
/// section bar that moves.
#[component]
fn Played(fill: ReadSignal<f64>, colour: String) -> Element {
    count(|renders| &renders.section_fill);
    let played = (fill() * 100.0).clamp(0.0, 100.0);
    rsx! {
        div {
            style: "position: absolute; left: 0; top: 0; height: 100%; width: {played}%; background-color: {colour}; opacity: 0.8;",
        }
    }
}

#[cfg(test)]
mod tests;
