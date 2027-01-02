//! The bars round a page: over it the way back, the song, what the foot is
//! for, the position and the line; under it the song's sections, the
//! transport and the pages.

use dioxus::prelude::*;
use progress_view_model::{Song, seek_to_fraction};
use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

use crate::far::Far;
use crate::frame::{Frame, Kept, Mode, Page, Slots};
use crate::icon::{I, Icon};
use crate::sheet::{Showing, Under};
use crate::{Touch, heard, play};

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
pub(crate) fn Top(on_back: Callback<()>, width: f64, listening: bool, tools: Option<Element>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let title = use_memo(move || touch.open_song().title);
    let timeline = use_context::<Option<ReadSignal<timeline::Timeline>>>();
    let mode = frame.mode().name();
    if let Some(library) = try_use_context::<launcher_view::PhoneHome>()
        && (library.visible)()
    {
        return rsx! { LibraryTitle {playing_song:true} };
    }
    let listed = frame.page() == Page::Songs;
    let listen = listed || frame.page() == Page::Play;
    let mut shows = frame.shows;
    rsx! {
        div { class: "st-topbar",
            if listen {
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
            } else {
                div { class:"st-page-tools",
                    if let Some(tools) = tools {
                        {tools}
                    } else if matches!(frame.page(), Page::Tracks | Page::Arrange) {
                        if let Some(timeline) = timeline { TrackTools { timeline, width } }
                        ClearSolo {}
                    } else {
                        crate::page_tools::PageTools { page:frame.page() }
                    }
                }
            }
            div { class: "st-capsule",
                if listen {
                    button { class: "for", "data-touch": "mode", aria_label: "Mode: {mode}", aria_haspopup: "menu", onclick: move |_| shows.set(Some(Showing::Menu)), "{mode}" }
                }
                At {}
                if listening {
                    button { class: "sign good", "data-touch": "listening", title: "Somebody is listening: nothing disturbs the sound", aria_label: "Somebody is listening",
                        onclick: move |_| shows.set(Some(Showing::More)),
                        Icon { name: I::Listening, size: 20 }
                    }
                }
                Sign {}
            }
            if let Some(timeline) = timeline {
                mixer_view::views::TrackViews { project:touch.project, timeline, phone:true, run:move |edit:mixer_view_model::Edit| touch.run.call(edit.into()) }
            }
            button { class: "st-options", "data-touch": "more", aria_label: "More", aria_haspopup: "dialog",
                onclick: move |_| shows.set(Some(Showing::More)), "•••"
            }
        }
    }
}

/// Clear all solos, including tracks outside the visible bank.
#[component]
pub fn ClearSolo() -> Element {
    let touch = use_context::<Touch>();
    let solos = use_memo(move || touch.project.read().mixer.strips().filter(|(_, strip)| strip.soloed).count());
    if solos() == 0 {
        return rsx! {};
    }
    rsx! {
        mixer_view::ClearSolo {
            count: solos(), title: "Clear solo", words: false, fingers: true,
            clear: move |_| touch.run.call(project::ProjectAction::from(mixer::MixerAction::ClearSolo).into()),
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
            if line == Line::Asks { span { class:"st-hear-word", "Tap to hear" } }
        }
    }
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

#[component]
pub(crate) fn Transport() -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let place = use_context::<play::Place>();
    let playing = (touch.playing)();
    let looping = (touch.looping)();
    let recording = (touch.recording)();
    let armed = use_memo(move || crate::record::is_armed(&touch.project.read()));
    rsx! {
        div { class: "st-transport",
            button { class: "main", "data-touch": "back", aria_label: "The section before", disabled: recording,
                onclick: move |_| frame.seek(play::back(&place.song.peek(), frame.peek_at(touch))),
                Icon { name: I::Back, size: 32 }
            }
            button { class: "main play", "data-touch": "play", aria_label: if playing { "Pause" } else { "Play" }, aria_pressed: "{playing}", onclick: move |_| play::toggle(touch),
                Icon { name: if playing { I::Pause } else { I::Play }, size: 42 }
            }
            button { class: "main", "data-touch": "forward", aria_label: "The section after", disabled: recording,
                onclick: move |_| {
                    if let Some(seconds) = play::forward(&place.song.peek(), frame.peek_at(touch)) {
                        frame.seek(seconds);
                    }
                },
                Icon { name: I::Forward, size: 32 }
            }
            if let Some(record) = touch.record.filter(|_| recording || frame.mode() == Mode::Record) {
                button { class: "st-rec", "data-touch": "record", aria_label: if recording { "Stop recording" } else { "Record" }, aria_pressed: "{recording}", disabled: !armed() && !recording,
                    onclick: move |_| record.call(()),
                    Icon { name: I::Dot, size: 26 }
                }
            }
            button { "data-touch": "loop", aria_label: "Loop this section", aria_pressed: "{looping}",
                onclick: move |_| {
                    for action in play::loop_press(&place.song.peek(), frame.peek_at(touch), looping) {
                        touch.run.call(action.into());
                    }
                },
                Icon { name: I::Loop, size: 26 }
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

/// Commands supplied by the window that owns the song.
#[derive(Clone, PartialEq, Default)]
pub struct Options {
    pub history: [Option<String>; 2],
    pub sessions: Option<Callback<()>>,
    pub master: Option<Callback<()>>,
    pub settings: Option<Callback<()>>,
    pub save: Option<Callback<()>>,
    /// Shows or puts away the keyboard to play from ([`Slots::keyboard`]).
    pub keyboard: Option<Callback<()>>,
    /// The Show page and Show Buttons, in place of what a set is run from
    /// ([`Slots::perform`]): there while a set is open.
    pub show: Option<Callback<()>>,
    pub show_buttons: Option<Callback<()>>,
    /// The edited kits: what moved in them, and locked in place or not.
    pub kits: Option<Element>,
    /// How the song's mastering section is played; none where no engine is:
    /// its effects are there all the same.
    pub mastering: Option<crate::Mastering>,
    /// Somebody listens where the song plays; none where that isn't known.
    pub undisturbed: Option<crate::Undisturbed>,
}

#[component]
pub(crate) fn More(options: Options, on_back: Callback<()>) -> Element {
    let touch = use_context::<Touch>();
    let frame = use_context::<Frame>();
    let mut shows = frame.shows;
    let kept = (frame.kept)();
    let mixer = use_context::<mixer_view::MasterSwitch>();
    let master = if frame.page() == Page::Mix {
        Some(mixer.toggle)
    } else {
        options.master
    };
    let timeline = use_context::<Option<ReadSignal<timeline::Timeline>>>();
    let sessions = options.sessions.unwrap_or(on_back);
    let home = use_callback(move |()| {
        frame.leave();
        sessions.call(());
    });
    let commands = [
        ("Keyboard", options.keyboard),
        ("Show", options.show),
        ("Show Buttons", options.show_buttons),
        ("Show master", master),
        ("Mastering", None),
        ("View", None),
        ("Settings", options.settings),
        ("Save", options.save),
        ("All sessions", Some(home)),
    ];
    rsx! {
        Under { name: "More", wide: true,
            div { class: "st-history",
                for (index, step) in options.history.into_iter().enumerate() {
                    {
                        let back = index == 0;
                        let (id, label, icon) = if back { ("undo", "Undo", I::Undo) } else { ("redo", "Redo", I::Redo) };
                        rsx! {
                            button { key: "{id}", "data-touch": id, disabled: step.is_none(),
                                onclick: move |_| touch.undo.call(back),
                                Icon { name: icon, size: 20 }
                                span { "{label}" if let Some(ref words) = step { small { "{words}" } } }
                            }
                        }
                    }
                }
            }
            {options.kits}
            hr {}
            if let Some(undisturbed) = options.undisturbed {
                crate::UndisturbedSwitch { undisturbed }
            }
            button { "data-touch": "progress", role: "switch", aria_checked: "{kept.progress}",
                onclick: move |_| frame.keep(Kept { progress: !kept.progress, ..kept }),
                "Show progress bar"
                span { class: "st-toggle" }
            }
            if let Some(timeline) = timeline.filter(|_| matches!(frame.page(),Page::Arrange|Page::Tracks)) {
                if frame.page() == Page::Arrange {
                    button { "data-touch": "group-follow", role: "switch", aria_checked: !timeline.read().view.independent,
                        onclick: move |_| {
                            let on = timeline.peek().view.independent;
                            touch.run.call(timeline::TimelineAction::SetGroupFollow { on }.into());
                        },
                        "Follow groups"
                        span { class: "st-toggle" }
                    }
                }
                button { onclick:move |_| { shows.set(None); add_track(touch,timeline); }, "Add track" }
            }
            if !matches!(frame.page(), Page::Play | Page::Songs) {
                button { "data-touch": "songs", onclick:move |_| frame.over(Page::Songs), "Songs" }
                if frame.page() == Page::Fx || frame.is_over() {
                    button { "data-touch": "leave", onclick:move |_| {
                        shows.set(None);
                        if !frame.out() { frame.go(Page::Play); }
                    }, "Back" }
                }
            }
            for (name, action) in commands.into_iter().filter(|(name, action)| !matches!(*name, "Keyboard" | "Show" | "Show Buttons") || action.is_some()) {
                button { key: "{name}", "data-touch-option": name, "data-touch": match name { "View" => Some("mode"), "Mastering" => Some("mastering"), "All sessions" => Some("sessions"), _ => None }, disabled: name == "Save" && action.is_none(),
                    onclick: move |_| {
                        if let Some(action) = action {
                            shows.set(None);
                            if matches!(name, "Show" | "Show Buttons") {
                                // Live's first page is where they are.
                                frame.keep(Kept { mode: Mode::Live, ..kept });
                                frame.go(Page::Play);
                            }
                            action.call(());
                        } else {
                            shows.set(Some(match name {
                                "View" => Showing::Menu,
                                "Mastering" => Showing::Mastering,
                                _ => Showing::Line,
                            }));
                        }
                    },
                    "{name}"
                }
            }
        }
    }
}

#[component]
fn TrackTools(timeline: ReadSignal<timeline::Timeline>, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let arrange = use_context::<Frame>().page() == Page::Arrange;
    let snap = timeline.read().view.snap;
    let solo = use_memo(move || touch.project.read().mixer.strips().any(|(_, strip)| strip.soloed));
    rsx! {
        if arrange {
            button { "data-touch": "snap", aria_label:"Snap", aria_pressed:"{snap}", onclick:move |_| touch.run.call(timeline::TimelineAction::SetSnap { on: !snap }.into()),
                svg { width: "22", height:"22", view_box:"0 0 24 24",fill:"none",stroke:"currentColor",stroke_width:"2",
                    path { d:"M4 4v9a8 8 0 0 0 16 0V4h-5v9a3 3 0 0 1-6 0V4zM4 8h5m6 0h5" }
                }
            }
            button { "data-touch":"fit", aria_label:"Zoom to song", onclick:move |_| {
                let end = timeline_view_model::commands::song_end(&touch.project.peek()).max(1.);
                let zoom = ((width-8.) / end).clamp(timeline::MIN_ZOOM,timeline::MAX_ZOOM);
                touch.run.call(timeline::TimelineAction::SetZoom { zoom }.into());
                touch.run.call(timeline::TimelineAction::ScrollTo { at: 0. }.into());
            },
                svg { width:"22", height:"22", view_box:"0 0 24 24",fill:"none",stroke:"currentColor",stroke_width:"1.8",
                    path { d:"M3 5v14M21 5v14M6 12h12M9 9l-3 3 3 3m6-6 3 3-3 3" }
                }
            }
        }
        if !arrange || !solo() || width >= 390. {
            button { "data-touch":"insert-track", aria_label:"Add track", onclick:move |_| add_track(touch,timeline), Icon {name:I::More,size:22} }
        }
    }
}

fn add_track(touch: Touch, timeline: ReadSignal<timeline::Timeline>) {
    let edit = {
        let here = timeline.peek();
        timeline_view_model::gesture::add_track_under(&touch.project.peek(), &here.view.folded, &here.presence.tracks).edit
    };
    touch.run.call(edit);
}

#[component]
pub(crate) fn LibraryTitle(playing_song: bool) -> Element {
    rsx! {
        div {class:"st-topbar library-top",
            launcher_view::LibraryTools {}
            if playing_song {div {class:"st-capsule", At {} Sign {}}}
        }
    }
}

#[component]
pub(crate) fn LibrarySong() -> Element {
    let mut library = use_context::<launcher_view::PhoneHome>();
    let touch = use_context::<Touch>();
    let title = touch.open_song().title;
    let playing = (touch.playing)();
    rsx! {
        div {class:"library-song",
            button { "data-library-resume":"", aria_label:"Return to {title}",onclick:move |_|library.visible.set(false),
                span {"{title}"} Icon{name:I::Leave,size:18}
            }
            button { "data-library-play":"", aria_label:if playing {"Stop"} else {"Play"},onclick:move |_|play::toggle(touch),
                if playing {span {class:"stop"}} else {Icon{name:I::Play,size:22}}
            }
        }
    }
}
