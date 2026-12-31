//! The title bar's middle, as Logic's top bar: the panels to open (Mixer,
//! Controls, Editor) at its left; then, as one unit, the transport (back a
//! section, play or pause, record, loop, on a section), the display (where
//! the playhead is, the tempo with its note value, the time signature, the
//! timebase) and the click and count-in (the owner, 2026-12-15).
//!
//! Its menus open over the window from its root ([`TitleMenuHere`]): the
//! bar's slot would clip them. Each control is a press on desktop and touch
//! alike; the display's menus open on a press of the display's own parts
//! (the clock's units, the note value, the timebase), so an iPad needs no
//! right-click.

use std::{cell::Cell, rc::Rc};

use dioxus::prelude::*;
use tempo_map::BarPosition;
use timeline_view_model::song_lanes::{InEffect, in_effect, set_signature};

use crate::presses::Press;
use crate::screen::{Screen, ScreenHandle, Shown};

// ── Look: the family's bars (app-frame) ─────────────────────────────

use app_frame::bar::{Divider, Group, Pill, pill_button, pill_button_with};
use app_frame::look::{DIM, FAINT, INK, PILL, PURPLE, RIM, YELLOW};
use app_frame::song::{Asks, DragNumber, NoteValue, Song, SongDisplay};

// ── What the display shows, kept per window ─────────────────────────────

/// How the clock says where the playhead is (REAPER's time units).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimeUnit {
    MeasuresBeats,
    MinutesSeconds,
    Seconds,
    Samples,
    Frames,
}

impl TimeUnit {
    pub const ALL: [TimeUnit; 5] = [
        TimeUnit::MeasuresBeats,
        TimeUnit::MinutesSeconds,
        TimeUnit::Seconds,
        TimeUnit::Samples,
        TimeUnit::Frames,
    ];

    fn name(self) -> &'static str {
        match self {
            TimeUnit::MeasuresBeats => "Measures.Beats",
            TimeUnit::MinutesSeconds => "Minutes:Seconds",
            TimeUnit::Seconds => "Seconds",
            TimeUnit::Samples => "Samples",
            TimeUnit::Frames => "Hours:Minutes:Seconds:Frames",
        }
    }
}

/// The display's choices: the clock's units (and a second line's), the
/// tempo's note value. This window's, not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    pub primary: Option<TimeUnit>,
    pub secondary: Option<TimeUnit>,
    pub note: NoteValue,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            primary: None,
            secondary: Some(TimeUnit::MinutesSeconds),
            note: NoteValue::Quarter,
        }
    }
}

/// Open `which` under `x` across the window (px), or shut it when it's open.
fn toggle_menu(screen: &Screen, which: Menu, x: f64) {
    let (mut menu, mut at) = (screen.title_menu, screen.title_menu_at);
    if *menu.peek() == Some(which) {
        menu.set(None);
    } else {
        at.set(x);
        menu.set(Some(which));
    }
}

/// A title menu's width, px.
const MENU_W: f64 = 280.0;

/// Which of the bar's menus is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Menu {
    Clock,
    Note,
    Timebase,
    CountIn,
    /// The click's settings (a right press on it).
    Click,
}

// ── The clock's words (plain functions) ────────────────────────────────

/// Where `seconds` is, said in `unit`, at a steady `bpm` (quarter notes) in
/// `numerator`/`denominator`, `rate` samples a second.
#[must_use]
#[cfg(test)]
pub fn clock(unit: TimeUnit, seconds: f64, bar: BarPosition, rate: u32) -> String {
    clock_at(unit, seconds, bar, rate, timeline::FrameRate::default())
}

fn clock_at(unit: TimeUnit, seconds: f64, bar: BarPosition, rate: u32, fps: timeline::FrameRate) -> String {
    use timeline::RulerMode;
    match unit {
        TimeUnit::MeasuresBeats => bar.to_string(),
        TimeUnit::Seconds => format!("{:.3}", seconds.max(0.)),
        TimeUnit::MinutesSeconds => RulerMode::Time.label(seconds, rate, fps),
        TimeUnit::Samples => RulerMode::Samples.label(seconds, rate, fps),
        TimeUnit::Frames => RulerMode::Frames.label(seconds, rate, fps),
    }
}

fn timebase_name(timebase: timebase::Timebase) -> &'static str {
    match timebase {
        timebase::Timebase::Time => "Time",
        timebase::Timebase::Beats => "Beats (position, length, rate)",
        timebase::Timebase::BeatsPosition => "Beats (position only)",
        timebase::Timebase::BeatsStretch => "Beats (auto-stretch at tempo changes)",
    }
}

// ── The bar's parts ─────────────────────────────────────────────────────

/// Keep the transport centred. Each end has half of the space
/// left by the middle, even when the other end is empty.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Groups {
    pub panels: bool,
    pub views: bool,
    pub rate: bool,
    pub click: bool,
    pub tempo: bool,
    pub monitor: bool,
    pub position: bool,
}
pub(crate) fn groups(width: f64) -> Groups {
    Groups {
        views: width >= 1320.,
        panels: width >= 1080.,
        rate: width >= 1000.,
        click: width >= 740.,
        tempo: width >= 640.,
        monitor: width >= 490.,
        position: width >= 420.,
    }
}

/// How wide the bar's middle is, px: each of its parts that's shown.
fn middle(groups: Groups) -> f64 {
    200. + 64. * f64::from(groups.monitor) + 144. * f64::from(groups.position) + 192. * f64::from(groups.tempo)
}

/// How wide the panels' buttons at the bar's left are, px.
const PANELS: f64 = 232.;
/// How much must be left between the panels and the middle for "Solo 12 ×",
/// px. (Both are counted 36 px wider than they're drawn, together.)
const SOLO: f64 = 48.;

/// Whether what's soloed has room for its words left of the transport, in a
/// bar `width` wide: else its count alone.
fn solo_in_words(width: f64, groups: Groups) -> bool {
    (width - middle(groups)) / 2. - PANELS * f64::from(groups.panels) >= SOLO
}

/// The bar's middle, centred whatever is either side: the transport,
/// then the display's groups (the position with its loop, the tempo and
/// time signature, the timebase), then the click and count-in.
#[component]
pub(crate) fn TitleMiddle(screen: ScreenHandle, width: f64, groups: Groups) -> Element {
    rsx! {
        div { style: "position:absolute; top:0; bottom:0; left:50%; transform:translateX(-50%); z-index:5; display:flex; align-items:center; gap:6px;",
            Soloed { screen: screen.clone(), words: solo_in_words(width, groups) }
            Transport { screen: screen.clone() }
            if groups.monitor { crate::monitor::Button { screen: screen.clone() } }
            if groups.position { Position { screen: screen.clone() } }
            if groups.tempo { TempoAndMeter { screen } }
        }
    }
}

/// Says what's soloed, `names`: the first few of many.
fn soloed(names: &[String]) -> String {
    let first = names.iter().take(6).map(String::as_str).collect::<Vec<_>>().join(", ");
    match names.len().saturating_sub(6) {
        0 => format!("Soloed: {first}. Press to clear"),
        more => format!("Soloed: {first} and {more} more. Press to clear"),
    }
}

/// How many tracks are soloed, left of the transport while any is: one that's
/// out of sight, or in a shut folder, silences the song all the same. A press
/// clears them. Beside the middle, so nothing moves as it comes and goes.
#[component]
fn Soloed(screen: ScreenHandle, words: bool) -> Element {
    let screen = screen.0;
    let project = screen.project;
    let names = use_memo(move || {
        let song = project.read();
        let soloed = song.tracks.all().iter().filter(|track| song.mixer.strip(track.id).soloed);
        soloed.map(|track| track.name.clone()).collect::<Vec<_>>()
    });
    let names = names();
    let count = names.len();
    let title = if count == 0 { "Clear solo".into() } else { soloed(&names) };
    rsx! {
        div { style: "position:absolute; right:100%; top:0; bottom:0; display:flex; align-items:center; padding-right:6px;",
            mixer_view::ClearSolo {
                count, title, words, fingers: false,
                clear: move |_| screen.run_action(mixer::MixerAction::ClearSolo.into()),
            }
        }
    }
}

/// The bar's right end: the click and the count-in, then the play rate
/// and the timebase, against the window's right edge (the owner, 2026-12-16).
#[component]
pub(crate) fn TitleRight(screen: ScreenHandle, groups: Groups) -> Element {
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:6px; padding:0 8px;",
            if groups.views { SongViews { screen: screen.clone() } }
            Click { screen: screen.clone() }
            if groups.rate { RateAndTimebase { screen: screen.clone() } }
            mixer_view::views::TrackViews { project:screen.0.project, timeline:screen.0.timeline, run:move |edit:mixer_view_model::Edit| screen.0.run(edit.into()) }
        }
    }
}

/// The bar's left: the panels to show or hide: the browser, the inspector,
/// the mixer and the editor.
#[component]
pub fn TitleLeft(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    // Drawn again once the dock is built (it may not be yet), and when a
    // panel is opened or shut.
    let dock = screen.shown_dock();
    let _ = dock.map(|dock| dock.sets.read().active);
    let shows = |kind: &str| dock.is_some_and(|dock| in_front(&dock.space(), kind));
    // As X does: a panel of a group opens its group on it, or shuts it.
    let toggle = |kind: &'static str| {
        let toggling = screen.clone();
        EventHandler::new(move |()| toggling.run_action(workspace::DockAction::TogglePanelKind { kind: kind.to_owned() }.into()))
    };
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let (mixer, editor, browser) = (shows("mixer"), shows("midi editor"), shows(key_bindings::command::BROWSER));
    let inspector = shows(key_bindings::command::INSPECTOR);
    let mixer_glyph = rsx! { path { d: "M4 2.5v11M8 2.5v11M12 2.5v11M2.5 9h3M6.5 5h3M10.5 10.5h3", fill: "none", stroke: ink(mixer), stroke_width: "1.4", stroke_linecap: "round" } };
    let browser_glyph = rsx! { rect { x: "2", y: "3", width: "12", height: "10", rx: "1.5", fill: "none", stroke: ink(browser), stroke_width: "1.4" } path { d: "M6 3v10", stroke: ink(browser), stroke_width: "1.4" } };
    let editor_glyph = rsx! { path { d: "M3 12.5l1-3.5 6.5-6.5 2.5 2.5-6.5 6.5z M9.5 3.5l2.5 2.5", fill: "none", stroke: ink(editor), stroke_width: "1.4", stroke_linejoin: "round" } };
    let inspector_glyph = rsx! { circle { cx: "8", cy: "8", r: "5.5", fill: "none", stroke: ink(inspector), stroke_width: "1.4" } path { d: "M8 7.2v4M8 4.8v.2", stroke: ink(inspector), stroke_width: "1.6", stroke_linecap: "round" } };
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:6px; padding:0 8px;",
            // The left group: the browser and the Inspector, each its own (B, I).
            Pill {
                {pill_button("browser", "Browser (B)".to_owned(), browser.then_some("#3b82f6"), browser_glyph, toggle(key_bindings::command::BROWSER))}
                {pill_button("inspector", "Inspector (I)".to_owned(), inspector.then_some("#3b82f6"), inspector_glyph, toggle(key_bindings::command::INSPECTOR))}
            }
            // The bottom group: the mixer and the editor. A track's whole effect
            // chain is in the View menu (`command.toggle_effect_chain`).
            Pill {
                {pill_button("mixer", "Mixer".to_owned(), mixer.then_some("#3b82f6"), mixer_glyph, toggle("mixer"))}
                {pill_button("editor", "Editor".to_owned(), editor.then_some("#3b82f6"), editor_glyph, toggle("midi editor"))}
            }
        }
    }
}

/// Whether the window shows a panel of `kind`: its group open, and on it.
/// (A tab behind another's is in the layout and not on view: its button
/// isn't lit, and a press brings it to the front.)
fn in_front(space: &dock_model::dockspace::Dockspace, kind: &str) -> bool {
    space.of_kind(kind).any(|panel| {
        let stack = space.locate(panel.id).and_then(|(_, stack)| space.stack(stack));
        space.on_screen(panel.id) && stack.and_then(dock_model::dockspace::Stack::active_tab) == Some(panel.id)
    })
}

/// The song's own views, at the bar's right (the owner, 2026-12-16): its
/// progress bar (the top edge), its chart and its lyrics (the right side,
/// the chart over the lyrics).
#[component]
fn SongViews(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    // Drawn again once the dock is built (it may not be yet), and when a
    // panel is opened or shut.
    let dock = screen.shown_dock();
    let _ = dock.map(|dock| dock.sets.read().active);
    let shows = |kind: &str| dock.is_some_and(|dock| in_front(&dock.space(), kind));
    let toggle = |kind: &'static str| {
        let toggling = screen.clone();
        EventHandler::new(move |()| toggling.run_action(workspace::DockAction::TogglePanelKind { kind: kind.to_owned() }.into()))
    };
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let (chart, lyrics, notes) = (shows("chart"), shows(dock::builtin::kind::LYRICS), shows("notes"));
    let review = shows(key_bindings::command::REVIEW);
    // The progress bar is the top edge's transport panel: shown or hidden.
    let progress = dock.is_some_and(|dock| dock.space().edges.top.shown == dock_model::dockspace::Shown::Open);
    let showing = screen.clone();
    // The dock as it is when pressed: one kept from this render may not
    // have been built yet, or be gone (#1402).
    let toggle_progress = EventHandler::new(move |()| {
        showing.run_command(key_bindings::Command::ToggleProgressBar);
    });
    let progress_ink = ink(progress);
    let progress_glyph = rsx! { rect { x: "1.5", y: "5", width: "13", height: "6", rx: "1.5", fill: "none", stroke: progress_ink, stroke_width: "1.3" } rect { x: "3", y: "6.5", width: "5", height: "3", rx: "0.6", fill: progress_ink } };
    let chart_ink = ink(chart);
    let chart_glyph = rsx! { rect { x: "3", y: "2", width: "10", height: "12", rx: "1.5", fill: "none", stroke: chart_ink, stroke_width: "1.3" } path { d: "M5.5 5.5h5M5.5 8h5M5.5 10.5h3", stroke: chart_ink, stroke_width: "1.2", stroke_linecap: "round" } };
    let lyrics_ink = ink(lyrics);
    let lyrics_glyph =
        rsx! { path { d: "M3 4h10M3 7h8M3 10h10M3 13h6", fill: "none", stroke: lyrics_ink, stroke_width: "1.3", stroke_linecap: "round" } };
    let notes_ink = ink(notes);
    let notes_glyph = rsx! { path { d: "M3 2.5h7l3 3v8H3z M10 2.5v3h3 M5.5 8.5l1.5 1.5 3-3", fill: "none", stroke: notes_ink, stroke_width: "1.3", stroke_linejoin: "round", stroke_linecap: "round" } };
    let review_glyph = rsx! { path { d: "M2.5 3h11v8H8l-3 2.5V11H2.5z", fill: "none", stroke: ink(review), stroke_width: "1.3", stroke_linejoin: "round" } };
    rsx! {
        Pill {
            {pill_button("progress", (if progress { "Hide the progress bar" } else { "Show the progress bar" }).to_owned(), progress.then_some("#3b82f6"), progress_glyph, toggle_progress)}
            {pill_button("chart", "Chart".to_owned(), chart.then_some("#3b82f6"), chart_glyph, toggle("chart"))}
            {pill_button("lyrics", "Lyrics".to_owned(), lyrics.then_some("#3b82f6"), lyrics_glyph, toggle(dock::builtin::kind::LYRICS))}
            {pill_button("notes", "Notes: what to check, by where in the song".to_owned(), notes.then_some("#3b82f6"), notes_glyph, toggle("notes"))}
            {pill_button("review", "Review: the comments on the mix".to_owned(), review.then_some("#3b82f6"), review_glyph, toggle(key_bindings::command::REVIEW))}
        }
    }
}

/// Back a section, play, stop (the playhead stays where it stopped),
/// record, on a section. Back and on are the bar's presses (`presses.rs`):
/// back to this section's start, pressed again at it the one before; on to
/// the next.
#[component]
fn Transport(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let Shown {
        playing, recording, armed, ..
    } = (screen.transport)();
    let press = |pressed: Press| {
        let pressing = screen.clone();
        EventHandler::new(move |()| pressing.press(pressed))
    };
    let run = |action: transport::TransportAction| {
        let running = screen.clone();
        EventHandler::new(move |()| running.run_action(action.into()))
    };
    rsx! {
        app_frame::transport::TransportPill {
            shown: app_frame::transport::Shown { playing, recording, armed },
            presses: app_frame::transport::Presses {
                back: press(Press::Back),
                play: press(Press::Play),
                stop: run(transport::TransportAction::Stop),
                record: Some(press(Press::Record)),
                forward: press(Press::Forward),
            },
        }
    }
}

/// Where the playhead is, with the loop at the group's left edge
/// (REAPER's): the clock's units (and a second line's) on a press.
#[component]
fn Position(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let Shown { looping, rate, .. } = (screen.transport)();
    let prefs = (screen.title_prefs)();
    let at = f64::from((screen.playhead)());
    let bar = screen.project.read().tempo.bar_at(time::Seconds(at.max(0.0)));
    let rulers = screen.timeline.read().view.rulers;
    let unit = prefs.primary.unwrap_or(match rulers.main {
        timeline::RulerMode::Bars => TimeUnit::MeasuresBeats,
        timeline::RulerMode::Time => TimeUnit::MinutesSeconds,
        timeline::RulerMode::Frames => TimeUnit::Frames,
        timeline::RulerMode::Samples => TimeUnit::Samples,
    });
    let primary = clock_at(unit, at, bar, rate, rulers.rate);
    let secondary = prefs
        .secondary
        .filter(|secondary| *secondary != unit)
        .map(|second| clock_at(second, at, bar, rate, rulers.rate));
    let looper = screen.clone();
    let loop_ink = if looping { "#1a1a1a" } else { INK };
    let loop_glyph = rsx! { path { d: "M4 6.5h7.5l-2-2M12 9.5H4.5l2 2", fill: "none", stroke: loop_ink, stroke_width: "1.6", stroke_linecap: "round", stroke_linejoin: "round" } };
    rsx! {
        div { style: "flex:none; display:flex; align-items:stretch;",
            // The loop: a transport button, its half pill joined to the
            // display's left edge (REAPER's), yellow while it loops.
            div { style: "flex:none; height:34px; box-sizing:border-box; display:flex; align-items:center; padding:3px 2px 3px 3px; border-radius:999px 0 0 999px; background:{PILL}; border:1px solid {RIM}; border-right:none;",
                {pill_button("loop", (if looping { "Looping: press to stop" } else { "Loop the selection, else 4 bars" }).to_owned(), looping.then_some(YELLOW), loop_glyph, EventHandler::new(move |()| looper.press(Press::Loop)))}
            }
            Group { mark: "position", joined: true,
            div {
                "data-title-clock": "",
                title: "Where the playhead is: press for its units",
                style: "min-width:84px; display:flex; flex-direction:column; justify-content:center; gap:1px; padding:0 10px; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: {
                    let screen = screen.clone();
                    move |event: MouseEvent| {
                        event.stop_propagation();
                        toggle_menu(&screen, Menu::Clock, event.client_coordinates().x);
                    }
                },
                if unit == TimeUnit::MeasuresBeats {
                    BarsDragged { screen: ScreenHandle(screen.clone()), at, bar }
                } else {
                    span { style: "font-size:15px; line-height:16px; font-weight:600; font-variant-numeric:tabular-nums; white-space:nowrap;", {digits(primary,false)} }
                }
                span { style: "font-size:10px; line-height:11px; color:{DIM}; font-variant-numeric:tabular-nums; white-space:nowrap;",
                    {digits(secondary.unwrap_or_default(),true)}
                }
            }
            }
        }
    }
}

/// The tempo (its note value's menu on a press of the note, the BPM
/// dragged or typed), the time signature and the key (typed): the family's
/// display (`app_frame::song`), told the song's where the playhead is and
/// doing what it asks to that: the tempo change in effect there, or the
/// song's own tempo. While another program's clock is followed they are the
/// transport's, which is that program's.
#[component]
pub(crate) fn TempoAndMeter(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let (project, playhead, link) = (screen.project, screen.playhead, screen.link);
    let follows = use_memo(move || crate::link_mode::follows(&link.read()));
    // Worked out at every frame, drawn only when it changes.
    let here = use_memo(move || in_effect(&project.read().tempo, f64::from(playhead())));
    // The tempo change a drag began on: the song may play on past the next.
    let grabbed = use_hook(|| Rc::new(Cell::new(None::<InEffect>)));
    let shown = (screen.transport)();
    let (bpm, numerator, denominator) = if follows() {
        (shown.bpm, shown.numerator, shown.denominator)
    } else {
        let InEffect { bpm, signature, .. } = here();
        let count = |count: u32| u16::try_from(count).unwrap_or(u16::MAX);
        (bpm, count(signature.numerator), count(signature.denominator))
    };
    let prefs = (screen.title_prefs)();
    let (noting, setting, metering, keying) = (screen.clone(), screen.clone(), screen.clone(), screen.clone());
    let held = {
        let (screen, grabbed) = (screen.clone(), grabbed.clone());
        move |on: bool| {
            grabbed.set(on.then(|| *here.peek()));
            screen.platform.studio.borrow_mut().drag(on);
        }
    };
    // Gone with the tempo still held: that drag is over.
    use_drop({
        let screen = screen.clone();
        let grabbed = grabbed.clone();
        move || {
            if grabbed.take().is_some()
                && let Ok(mut studio) = screen.platform.studio.try_borrow_mut()
            {
                studio.drag(false);
            }
        }
    });
    // The key where the playhead is (read as the transport redraws this,
    // not at every frame).
    let key = {
        let project = screen.project.read();
        key_at(
            &timeline_view_model::song_lanes::key_marks(&project),
            f64::from(*screen.playhead.peek()),
        )
    };
    let key_shown = key.as_ref().map_or_else(String::new, |(_, name)| name.clone());
    let home_bpm = 120.0;
    let key_from = key.as_ref().map_or(0.0, |(at, _)| *at);
    rsx! {
        SongDisplay {
            song: Song { bpm, home_bpm, numerator, denominator, key: key_shown, note: prefs.note },
            asks: Asks {
                note: Some(EventHandler::new(move |x: f64| toggle_menu(&noting, Menu::Note, x))),
                tempo: EventHandler::new(move |bpm: f64| {
                    if *follows.peek() {
                        setting.run_action(transport::TransportAction::SetTempo { bpm }.into());
                    } else {
                        let on = grabbed.get().unwrap_or(*here.peek());
                        let edit = on.dragged(&setting.project.peek().tempo, bpm.clamp(tempo_map::MIN_BPM, tempo_map::MAX_BPM));
                        if let Some(edit) = edit {
                            setting.run(edit);
                        }
                    }
                }),
                held: Some(EventHandler::new(held)),
                meter: EventHandler::new(move |(numerator, denominator): (u16, u16)| {
                    if *follows.peek() {
                        metering.run_action(transport::TransportAction::SetMeter { numerator, denominator }.into());
                    } else {
                        let signature = tempo_map::TimeSignature::new(numerator.into(), denominator.into());
                        metering.run(set_signature(here.peek().signature_of, signature));
                    }
                }),
                key: EventHandler::new(move |text: String| {
                    if let Some(key) = timeline_view_model::song_lanes::parse_key(&text) {
                        keying.run(timeline_view_model::song_lanes::key_change(key_from, key));
                    }
                }),
                typed: None,
            },
        }
    }
}

/// The key in effect at `seconds` of `marks` (time order): where it
/// changed to it, and its name. None before the first.
fn key_at(marks: &[timeline_view_model::song_lanes::KeyMark], seconds: f64) -> Option<(f64, String)> {
    marks
        .iter()
        .take_while(|mark| mark.at <= seconds + 1e-9)
        .last()
        .map(|mark| (mark.at, mark.name.clone()))
}

/// The position as bar, beat and hundredths, each dragged (Logic's): the
/// edit cursor moves by bars, by beats (on into the next bar in its own
/// meter) or by hundredths of a beat, and the playhead with it.
#[component]
fn BarsDragged(screen: ScreenHandle, at: f64, bar: BarPosition) -> Element {
    let screen = screen.0;
    let from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0.0f64)));
    let (number, beat, hundredths) = (bar.bar, bar.beat, bar.hundredths());
    let part = move |part: timeline_view_model::song_lanes::BarPart| {
        let (screen, from) = (screen.clone(), from.clone());
        EventHandler::new(move |steps: Option<i32>| match steps {
            None => from.set(at),
            Some(steps) => {
                let to = timeline_view_model::song_lanes::shifted(&screen.project.peek().tempo, from.get(), part, steps);
                screen.run(timeline::TimelineAction::SetEditCursor { at: to }.into());
                screen.run_action(transport::TransportAction::Seek { seconds: to }.into());
            }
        })
    };
    let digit_style = "font-size:15px; line-height:16px; font-weight:600; font-variant-numeric:tabular-nums; white-space:nowrap;";
    rsx! {
        div { style: "display:flex; align-items:center; {digit_style}",
            DragNumber { mark: "bar", place: value_drag::Place::TitlePosition, px: 4.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Bar), {digits(format!("{number}"),false)} }
            span { style: "color:{DIM};", "." }
            DragNumber { mark: "beat", place: value_drag::Place::TitlePosition, px: 4.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Beat), {digits(format!("{beat}"),false)} }
            span { style: "color:{DIM};", "." }
            DragNumber { mark: "sub", place: value_drag::Place::TitlePosition, px: 2.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Sub), {digits(format!("{hundredths:02}"),false)} }
        }
    }
}

/// How fast the play rate turns: this many steps of a drag double it.
const RATE_STEPS: f64 = 120.0;
/// The play rate's range: a quarter to four times its own speed.
const RATE_RANGE: (f64, f64) = (0.25, 4.0);

/// The play rate `steps` of a drag on from `from`: on a doubling scale,
/// inside [`RATE_RANGE`], landing on 1 when it passes near it.
#[must_use]
pub fn dragged_rate(from: f64, steps: i32) -> f64 {
    let rate = (from.max(RATE_RANGE.0) * 2f64.powf(f64::from(steps) / RATE_STEPS)).clamp(RATE_RANGE.0, RATE_RANGE.1);
    if (rate - 1.0).abs() < 0.006 {
        1.0
    } else {
        (rate * 100.0).round() / 100.0
    }
}

/// Where `rate` points on its dial, degrees from straight up: -135 at a
/// quarter speed, 0 at its own, 135 at four times.
#[must_use]
pub fn rate_angle(rate: f64) -> f64 {
    (rate.clamp(RATE_RANGE.0, RATE_RANGE.1).log2() / 2.0 * 135.0).clamp(-135.0, 135.0)
}

/// The play rate's dial (dragged up or down, locked; a double press puts it
/// back to its own speed), and whether recordings keep their pitch at it.
/// In the title bar, and in the phone's sliding track panel.
#[component]
pub(crate) fn PlayRate(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let Shown {
        play_rate: rate,
        preserve_pitch: preserves,
        ..
    } = (screen.transport)();
    let preserving = screen.clone();
    let from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(1.0f64)));
    let (turning, resetting) = (screen.clone(), screen.clone());
    let angle = rate_angle(rate).to_radians();
    let (tip_x, tip_y) = (8.0 + 5.0 * angle.sin(), 8.0 - 5.0 * angle.cos());
    let lit = if (rate - 1.0).abs() > 1e-6 { YELLOW } else { INK };
    let note = if preserves { YELLOW } else { INK };
    rsx! {
        div { style: "display:flex; align-items:stretch;",
            DragNumber {
                mark: "rate",
                place: value_drag::Place::TitleRate,
                px: 2.0,
                ondrag: EventHandler::new(move |steps: Option<i32>| match steps {
                    None => from.set(rate),
                    Some(steps) => turning.run_action(transport::TransportAction::SetPlayRate { rate: dragged_rate(from.get(), steps) }.into()),
                }),
                onreset: EventHandler::new(move |()| resetting.run_action(transport::TransportAction::SetPlayRate { rate: 1.0 }.into())),
                div { title: "Play rate: drag it up or down; a double press, its own speed", style: "display:flex; align-items:center; gap:5px; padding:0 8px 0 10px;",
                    svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                        circle { cx: "8", cy: "8", r: "6.3", fill: "none", stroke: RIM, stroke_width: "1.4" }
                        line { x1: "8", y1: "8", x2: "{tip_x:.2}", y2: "{tip_y:.2}", stroke: lit, stroke_width: "1.6", stroke_linecap: "round" }
                    }
                    span { style: "min-width:34px; font-size:12px; font-weight:600; font-variant-numeric:tabular-nums; color:{lit};", "{rate:.2}×" }
                }
            }
            div {
                "data-title-preserve-pitch": "{preserves}",
                title: if preserves { "Pitch is kept at any play rate: press to let it follow the speed" } else { "Pitch follows the play rate: press to keep it" },
                style: "padding:0 8px 0 2px; display:flex; align-items:center; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    preserving.run_action(transport::TransportAction::SetPlayPreservePitch { on: !preserves }.into());
                },
                // A note, held (a line under it) while its pitch is kept.
                svg { width: "14", height: "16", view_box: "0 0 14 16", style: "width:14px; height:16px;",
                    ellipse { cx: "5", cy: "10", rx: "2.8", ry: "2.1", fill: note }
                    path { d: "M7.6 10V2.5l3.4 1.6", fill: "none", stroke: note, stroke_width: "1.4", stroke_linecap: "round" }
                    if preserves {
                        path { d: "M1.5 14.5h11", fill: "none", stroke: YELLOW, stroke_width: "1.4", stroke_linecap: "round" }
                    }
                }
            }
        }
    }
}

/// The play rate and the project's timebase (its menu on a press), together
/// at the bar's right: how the song's time runs.
#[component]
fn RateAndTimebase(screen: ScreenHandle) -> Element {
    let handle = screen.clone();
    let screen = screen.0;
    let timebase = screen.project.read().timebases.project;
    rsx! {
        Group { mark: "rate",
            PlayRate { screen: handle }
            Divider {}
            div {
                "data-title-timebase": "{timebase_name(timebase)}",
                title: "Timebase: {timebase_name(timebase)}",
                style: "width:38px; display:flex; align-items:center; justify-content:center; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: {
                    let screen = screen.clone();
                    move |event: MouseEvent| {
                        event.stop_propagation();
                        toggle_menu(&screen, Menu::Timebase, event.client_coordinates().x);
                    }
                },
                svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;",
                    ellipse { cx: "8", cy: "5", rx: "5.5", ry: "2.2", fill: "none", stroke: INK, stroke_width: "1.3" }
                    path { d: "M2.5 5v5.5c0 1.2 2.5 2.2 5.5 2.2s5.5-1 5.5-2.2V5", fill: "none", stroke: INK, stroke_width: "1.3" }
                }
            }
        }
    }
}

/// A cell of the display that's typed in: what it shows until pressed, a
/// field while typing; Enter or leaving it takes what's typed.
#[component]
fn TypedCell(
    mark: &'static str,
    title: &'static str,
    shown: String,
    under: &'static str,
    width: u32,
    ontake: EventHandler<String>,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let mut take = move || {
        if let Some(text) = typed.peek().clone() {
            ontake.call(text);
        }
        typed.set(None);
    };
    let value = typed().unwrap_or_else(|| shown.clone());
    rsx! {
        div { "data-title-typed": "{mark}", title: "{title}", style: "display:flex; flex-direction:column; align-items:center; justify-content:center; gap:1px; padding:0 10px;",
            onpointerdown: move |event| event.stop_propagation(),
            input {
                r#type: "text",
                value: "{value}",
                style: "width:{width}px; height:16px; padding:0; border:none; background:transparent; color:{INK}; font-size:15px; line-height:16px; font-weight:600; text-align:center; font-variant-numeric:tabular-nums;",
                oninput: move |event| typed.set(Some(event.value())),
                onkeydown: move |event| {
                    if event.key().to_string() == "Enter" {
                        take();
                    }
                },
                onblur: move |_| take(),
            }
            span { style: "font-size:9px; line-height:10px; letter-spacing:0.08em; color:{FAINT};", "{under}" }
        }
    }
}

/// The click and the count-in, purple when on (Logic's).
#[component]
fn Click(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let Shown { metronome, .. } = (screen.transport)();
    let clicking = screen.clone();
    let click_ink = if metronome { "#ffffff" } else { INK };
    let click = rsx! { path { d: "M5.5 13.5h5L9 3H7zM8 9.5l3.5-6", fill: "none", stroke: click_ink, stroke_width: "1.4", stroke_linejoin: "round", stroke_linecap: "round" } };
    let opening = screen.clone();
    let open = move |which: Menu| {
        let screen = opening.clone();
        EventHandler::new(move |x: f64| toggle_menu(&screen, which, x))
    };
    rsx! {
        Pill {
            // A press turns it on or off; a right press, its settings.
            {pill_button_with("click", (if metronome { "Click on (right press: its settings)" } else { "Click off (right press: its settings)" }).to_owned(), metronome.then_some(PURPLE), click, EventHandler::new(move |()| {
                let on = !clicking.transport.peek().metronome;
                clicking.run_action(transport::TransportAction::SetMetronome { on }.into());
            }), Some(open(Menu::Click)))}
        }
    }
}

// ── The menus, over the window ──────────────────────────────────────────

/// A line of a menu: a heading, or a choice (ticked when it's the one;
/// none to press when it can't be chosen now).
enum Row {
    Head(&'static str),
    Item {
        label: String,
        checked: bool,
        pick: Option<EventHandler<()>>,
    },
}

fn item(label: impl Into<String>, checked: bool, pick: Option<EventHandler<()>>) -> Row {
    Row::Item {
        label: label.into(),
        checked,
        pick,
    }
}

/// The bar's open menu, under the bar's middle; a press outside shuts it.
#[component]
pub fn TitleMenuHere() -> Element {
    let screen: Screen = use_context();
    let mut menu = screen.title_menu;
    let Some(open) = menu() else { return rsx! {} };
    let mut prefs = screen.title_prefs;
    let now = prefs();
    let mut shut = move || menu.set(None);
    // Dropped down under what opened it, kept inside the window.
    let wide = try_use_context::<crate::screen::Viewport>().map_or(1440.0, |crate::screen::Viewport(size)| size.peek().0);
    let left = ((screen.title_menu_at)() - 24.0).clamp(8.0, (wide - MENU_W - 20.0).max(8.0));
    let rows: Vec<Row> = match open {
        Menu::Clock => {
            let mut rows = vec![Row::Head("Show the playhead as")];
            rows.push(item(
                "Follow primary ruler",
                now.primary.is_none(),
                Some(EventHandler::new(move |()| prefs.write().primary = None)),
            ));
            rows.extend(TimeUnit::ALL.into_iter().map(|unit| {
                item(
                    unit.name(),
                    now.primary == Some(unit),
                    Some(EventHandler::new(move |()| prefs.write().primary = Some(unit))),
                )
            }));
            rows.push(Row::Head("Under it"));
            rows.push(item(
                "Nothing",
                now.secondary.is_none(),
                Some(EventHandler::new(move |()| prefs.write().secondary = None)),
            ));
            rows.extend(TimeUnit::ALL.into_iter().map(|unit| {
                item(
                    unit.name(),
                    now.secondary == Some(unit),
                    Some(EventHandler::new(move |()| prefs.write().secondary = Some(unit))),
                )
            }));
            rows.push(Row::Head("Record mode"));
            let mode = screen.project.read().recording.mode;
            let (normal, punch) = (screen.clone(), screen.clone());
            rows.push(item(
                "Normal",
                matches!(mode, recording::RecordMode::Normal),
                Some(EventHandler::new(move |()| {
                    normal.run_action(
                        recording::RecordingAction::SetRecordMode {
                            mode: recording::RecordMode::Normal,
                        }
                        .into(),
                    );
                })),
            ));
            let selection = screen
                .platform
                .studio
                .borrow()
                .timeline()
                .presence
                .time_selection
                .filter(|range| range.end - range.start >= 0.01);
            rows.push(item(
                if selection.is_some() {
                    "Punch in on the time selection"
                } else {
                    "Punch in on the time selection (make one first)"
                },
                matches!(mode, recording::RecordMode::Punch { .. }),
                selection.map(|range| {
                    EventHandler::new(move |()| {
                        punch.run_action(
                            recording::RecordingAction::SetRecordMode {
                                mode: recording::RecordMode::Punch {
                                    start: range.start,
                                    end: range.end,
                                },
                            }
                            .into(),
                        );
                    })
                }),
            ));
            rows
        }
        Menu::Note => NoteValue::ALL
            .into_iter()
            .map(|note| {
                item(
                    note.name(),
                    now.note == note,
                    Some(EventHandler::new(move |()| prefs.write().note = note)),
                )
            })
            .collect(),
        Menu::Timebase => {
            let current = screen.project.read().timebases.project;
            [
                timebase::Timebase::Time,
                timebase::Timebase::Beats,
                timebase::Timebase::BeatsPosition,
                timebase::Timebase::BeatsStretch,
            ]
            .into_iter()
            .map(|timebase| {
                let setting = screen.clone();
                item(
                    format!("Project timebase: {}", timebase_name(timebase)),
                    current == timebase,
                    Some(EventHandler::new(move |()| {
                        setting.run_action(timebase::TimebaseAction::SetProjectTimebase { timebase }.into())
                    })),
                )
            })
            .collect()
        }
        Menu::CountIn | Menu::Click => {
            let pre_roll = screen.project.read().recording.pre_roll;
            let mut rows = Vec::new();
            if open == Menu::Click {
                let metronome = screen.transport.peek().metronome;
                let clicking = screen.clone();
                rows.push(Row::Head("Click"));
                rows.push(item(
                    "Click while playing and recording",
                    metronome,
                    Some(EventHandler::new(move |()| {
                        clicking.run_action(transport::TransportAction::SetMetronome { on: !metronome }.into())
                    })),
                ));
                // What the engine's click can't change yet: said, not offered.
                rows.push(item("Level, accent and sound: not in the engine yet", false, None));
            }
            let counting = screen.clone();
            let count_in = pre_roll.count_in;
            rows.push(Row::Head("Count-in"));
            rows.push(item(
                "Count in before recording",
                count_in,
                Some(EventHandler::new(move |()| {
                    counting.run_action(recording::RecordingAction::SetCountIn { on: !count_in }.into())
                })),
            ));
            rows.extend([1.0, 2.0, 4.0].into_iter().map(|bars: f64| {
                let setting = screen.clone();
                item(
                    format!("Count in {bars} {}", if bars == 1.0 { "bar" } else { "bars" }),
                    (pre_roll.measures - bars).abs() < 0.001,
                    Some(EventHandler::new(move |()| {
                        setting.run_action(recording::RecordingAction::SetPreRoll { measures: bars }.into())
                    })),
                )
            }));
            rows
        }
    };
    // The kit's menu: a heading over each group and a line between groups,
    // a row lit under the pointer and by the arrow keys.
    let mut listed = Vec::new();
    let mut picks: Vec<Option<EventHandler<()>>> = Vec::new();
    for row in rows {
        match row {
            Row::Head(label) => {
                if !listed.is_empty() {
                    listed.push(components::MenuRow::Separator);
                    picks.push(None);
                }
                listed.push(components::MenuRow::Heading(label.to_owned()));
                picks.push(None);
            }
            Row::Item { label, checked, pick } => {
                listed.push(components::MenuRow::Item {
                    label,
                    checked,
                    enabled: pick.is_some(),
                });
                picks.push(pick);
            }
        }
    }
    rsx! {
        div { "data-title-menu": "{open:?}", style: "display:contents;",
            components::Menu {
                rows: listed,
                left,
                top: 4.0,
                width: MENU_W,
                on_pick: move |n: usize| {
                    if let Some(Some(pick)) = picks.get(n) {
                        pick.call(());
                    }
                },
                on_close: move |()| shut(),
            }
        }
    }
}

/// Keep the text's space and pointer target while its digits change.
fn digits(text: String, secondary: bool) -> Element {
    #[cfg(target_arch = "wasm32")]
    return rsx! {span{"{text}"}};
    #[cfg(not(target_arch = "wasm32"))]
    {
        use mixer_canvas::readout::{Reading, Readout};
        let width = text.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect::<String>();
        rsx! {
            span{style:"display:inline-block;position:relative;",
                span{aria_hidden:"true",style:"color:transparent;","{width}"}
                Readout{value:Reading::Clock{text,secondary},style:"position:absolute;left:0;top:0;width:100%;height:100%;"}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centred_transport_leaves_each_end_its_own_room() {
        for width in 320..=1600 {
            let g = super::groups(f64::from(width));
            let middle = middle(g) as i32;
            let right = 64 * i32::from(g.click) + 136 * i32::from(g.rate) + 160 * i32::from(g.views);
            let left = PANELS as i32 * i32::from(g.panels);
            assert!(middle + 2 * left.max(right) <= width, "{width} {g:?}");
        }
        assert!(super::groups(790.).tempo);
    }
    #[test]
    fn what_is_soloed_has_room_beside_the_transport() {
        for width in 700..=3440 {
            let width = f64::from(width);
            let g = super::groups(width);
            let free = (width - middle(g)) / 2. - PANELS * f64::from(g.panels);
            assert!(free >= if solo_in_words(width, g) { SOLO } else { 8. }, "{width}: {free}");
        }
        assert!(solo_in_words(1280., super::groups(1280.)), "a small laptop has its words");
        let names: Vec<String> = (1..=8).map(|n| format!("T{n}")).collect();
        assert_eq!(soloed(&names[..2]), "Soloed: T1, T2. Press to clear");
        assert_eq!(soloed(&names), "Soloed: T1, T2, T3, T4, T5, T6 and 2 more. Press to clear");
    }
    #[test]
    fn only_the_view_in_front_of_its_group_is_lit() {
        use dock_model::dockspace::{Dockspace, Place, Shown, Side};
        let mut space = Dockspace::empty();
        let mixer = space.open("mixer", Place::Edge(Side::Bottom)).expect("the bottom group");
        space.open("fx-row", Place::Edge(Side::Bottom)).expect("a tab beside it");
        space.activate(mixer).expect("there");
        assert!(in_front(&space, "mixer") && !in_front(&space, "fx-row"));
        space.set_shown(Side::Bottom, Shown::Hidden);
        assert!(!in_front(&space, "mixer"), "its group is shut");
    }

    #[test]
    fn the_clock_says_measures_beats_as_reaper_does() {
        // 120 bpm, 4/4: a beat is 0.5 s, a bar 2 s.
        let at = |bar, beat, fraction| BarPosition { bar, beat, fraction };
        assert_eq!(clock(TimeUnit::MeasuresBeats, 0.0, at(1, 1, 0.0), 48_000), "1.1.00");
        assert_eq!(clock(TimeUnit::MeasuresBeats, 6.25, at(4, 1, 0.5), 48_000), "4.1.50");
        assert_eq!(
            clock(TimeUnit::MeasuresBeats, 30.0, at(17, 5, 0.0), 48_000),
            "17.5.00",
            "a 5/4 bar counts to 5"
        );
        assert_eq!(clock(TimeUnit::MinutesSeconds, 66.5, at(1, 1, 0.0), 48_000), "1:06.500");
        assert_eq!(clock(TimeUnit::Seconds, 6.0, at(1, 1, 0.0), 48_000), "6.000");
        assert_eq!(clock(TimeUnit::Samples, 1.0, at(1, 1, 0.0), 48_000), "48000");
        assert_eq!(clock(TimeUnit::Frames, 61.5, at(1, 1, 0.0), 48_000), "0:01:01:15");
    }

    #[test]
    fn the_play_rate_doubles_over_a_drag_and_lands_on_its_own_speed() {
        assert_eq!(dragged_rate(1.0, 120), 2.0);
        assert_eq!(dragged_rate(1.0, -120), 0.5);
        assert_eq!(dragged_rate(1.0, 10_000), 4.0, "no faster than four times");
        assert_eq!(dragged_rate(0.99, 1), 1.0, "near its own speed: its own speed");
        assert_eq!(rate_angle(1.0), 0.0);
        assert_eq!(rate_angle(4.0), 135.0);
        assert_eq!(rate_angle(0.25), -135.0);
    }
}
