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

use dioxus::prelude::*;

use crate::presses::Press;
use crate::screen::{Screen, ScreenHandle, Shown};

// ── Look ────────────────────────────────────────────────────────────────

const PILL: &str = "#1b1c20";
const RIM: &str = "#2e3036";
const INK: &str = "#e5e7eb";
const DIM: &str = "#8b9099";
const FAINT: &str = "#5d6169";
const RAISED: &str = "#26292f";
const LCD: &str = "#0e0f11";
/// Logic's colours: playing green, recording red, looping yellow, the click
/// and count-in purple.
const GREEN: &str = "#22a559";
const RED: &str = "#e5484d";
const YELLOW: &str = "#f5c542";
const PURPLE: &str = "#8b5cf6";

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

/// The note a tempo is counted in: the BPM shows as so many of these a
/// minute (the transport's tempo is in quarter notes).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteValue {
    Half,
    Quarter,
    DottedQuarter,
    Eighth,
}

impl NoteValue {
    pub const ALL: [NoteValue; 4] = [NoteValue::Half, NoteValue::Quarter, NoteValue::DottedQuarter, NoteValue::Eighth];

    /// How many of this note a quarter note is.
    fn per_quarter(self) -> f64 {
        match self {
            NoteValue::Half => 0.5,
            NoteValue::Quarter => 1.0,
            NoteValue::DottedQuarter => 2.0 / 3.0,
            NoteValue::Eighth => 2.0,
        }
    }

    /// The note drawn (the font has no music symbols): a head, a stem,
    /// an eighth's flag, a dotted note's dot.
    fn drawn(self, ink: &'static str) -> Element {
        let hollow = self == NoteValue::Half;
        rsx! {
            svg { width: "14", height: "18", view_box: "0 0 14 18", style: "width:14px; height:18px;",
                ellipse { cx: "5", cy: "14", rx: "3.4", ry: "2.5", fill: if hollow { "none" } else { ink }, stroke: ink, stroke_width: "1.3", transform: "rotate(-20 5 14)" }
                path { d: "M8 13.5V2", stroke: ink, stroke_width: "1.3" }
                if self == NoteValue::Eighth {
                    path { d: "M8 2c0 3 4 3.5 4 7", fill: "none", stroke: ink, stroke_width: "1.3", stroke_linecap: "round" }
                }
                if self == NoteValue::DottedQuarter {
                    circle { cx: "11.5", cy: "14", r: "1.2", fill: ink }
                }
            }
        }
    }

    fn name(self) -> &'static str {
        match self {
            NoteValue::Half => "Half note",
            NoteValue::Quarter => "Quarter note",
            NoteValue::DottedQuarter => "Dotted quarter",
            NoteValue::Eighth => "Eighth note",
        }
    }
}

/// The display's choices: the clock's units (and a second line's), the
/// tempo's note value. This window's, not kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Prefs {
    pub primary: TimeUnit,
    pub secondary: Option<TimeUnit>,
    pub note: NoteValue,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            primary: TimeUnit::MeasuresBeats,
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
pub fn clock(unit: TimeUnit, seconds: f64, (bar, beat, fraction): (i32, i32, f64), rate: u32) -> String {
    let seconds = seconds.max(0.0);
    match unit {
        // The bar and beat as the tempo map has them there: each bar in its
        // own meter (a 7/8 bar counts to 7), every tempo change taken.
        TimeUnit::MeasuresBeats => format!("{bar}.{beat}.{:02}", (fraction.clamp(0.0, 0.999) * 100.0).floor() as i64),
        TimeUnit::MinutesSeconds => {
            let minutes = (seconds / 60.0).floor();
            format!("{}:{:06.3}", minutes as i64, seconds - minutes * 60.0)
        }
        TimeUnit::Seconds => format!("{seconds:.3}"),
        TimeUnit::Samples => format!("{}", (seconds * f64::from(rate)).round() as i64),
        TimeUnit::Frames => {
            let frames = (seconds * 30.0).floor() as i64;
            format!(
                "{}:{:02}:{:02}:{:02}",
                frames / 108_000,
                frames / 1_800 % 60,
                frames / 30 % 60,
                frames % 30
            )
        }
    }
}

/// The tempo as `note` counts it, a quarter-note `bpm` said so.
#[must_use]
pub fn shown_bpm(bpm: f64, note: NoteValue) -> f64 {
    bpm * note.per_quarter()
}

/// A tempo typed in `note`s back to quarter notes, if it's one.
#[must_use]
pub fn typed_bpm(text: &str, note: NoteValue) -> Option<f64> {
    let bpm = text.trim().parse::<f64>().ok()? / note.per_quarter();
    (20.0..=400.0).contains(&bpm).then_some(bpm)
}

/// A time signature typed as `7/8`, if it's one.
#[must_use]
pub fn typed_meter(text: &str) -> Option<(u16, u16)> {
    let (top, bottom) = text.trim().split_once('/')?;
    let (top, bottom) = (top.trim().parse::<u16>().ok()?, bottom.trim().parse::<u16>().ok()?);
    ((1..=64).contains(&top) && [1, 2, 4, 8, 16, 32, 64].contains(&bottom)).then_some((top, bottom))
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

/// A button of a pill: its glyph, lit in `lit`'s colour.
fn pill_button(mark: &'static str, title: String, lit: Option<&'static str>, glyph: Element, onclick: EventHandler<()>) -> Element {
    pill_button_with(mark, title, lit, glyph, onclick, None)
}

/// [`pill_button`] with a menu on a right press (`menu`).
fn pill_button_with(
    mark: &'static str,
    title: String,
    lit: Option<&'static str>,
    glyph: Element,
    onclick: EventHandler<()>,
    menu: Option<EventHandler<f64>>,
) -> Element {
    let bg = lit.unwrap_or("transparent");
    rsx! {
        div {
            key: "{mark}",
            "data-title-button": "{mark}",
            "data-lit": lit.is_some(),
            title: "{title}",
            style: "flex:none; width:36px; height:26px; display:flex; align-items:center; justify-content:center; border-radius:999px; background:{bg}; cursor:pointer;",
            onpointerdown: move |event| event.stop_propagation(),
            ondoubleclick: move |event| event.stop_propagation(),
            // A right press opens its menu (a secondary press: Blitz may not
            // send `contextmenu`).
            onmousedown: move |event| {
                if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Secondary)
                    && let Some(menu) = menu
                {
                    event.prevent_default();
                    event.stop_propagation();
                    menu.call(event.client_coordinates().x);
                }
            },
            onclick: move |event| {
                if event.trigger_button() != Some(dioxus::html::input_data::MouseButton::Secondary) {
                    onclick.call(());
                }
            },
            svg { width: "16", height: "16", view_box: "0 0 16 16", style: "width:16px; height:16px;", {glyph} }
        }
    }
}

/// A pill: its buttons as one unit.
#[component]
fn Pill(children: Element) -> Element {
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:2px; padding:3px; border-radius:999px; background:{PILL}; border:1px solid {RIM};",
            {children}
        }
    }
}

/// The bar's middle, centred whatever is either side: the transport,
/// then the display's groups (the position with its loop, the tempo and
/// time signature, the timebase), then the click and count-in.
#[component]
pub fn TitleMiddle(screen: ScreenHandle) -> Element {
    rsx! {
        div { style: "position:absolute; top:0; bottom:0; left:50%; transform:translateX(-50%); z-index:5; display:flex; align-items:center; gap:6px;",
            Transport { screen: screen.clone() }
            Position { screen: screen.clone() }
            TempoAndMeter { screen }
        }
    }
}

/// The bar's right end: the click and the count-in, then the play rate
/// and the timebase, against the window's right edge (the owner, 2026-12-16).
#[component]
pub fn TitleRight(screen: ScreenHandle) -> Element {
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:6px; padding:0 8px;",
            SongViews { screen: screen.clone() }
            Click { screen: screen.clone() }
            RateAndTimebase { screen }
        }
    }
}

/// The bar's left: the panels to show or hide (the browser, the mixer,
/// FX, the editor) and the song's progress bar.
#[component]
pub fn TitleLeft(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    // Drawn again once the dock is built (it may not be yet), and when a
    // panel is opened or shut.
    let dock = screen.shown_dock();
    let _ = dock.map(|dock| dock.sets.read().active);
    let shows = |kind: &str| dock.is_some_and(|dock| dock.shows(kind));
    // As X does: a panel of a group opens its group on it, or shuts it.
    let toggle = |kind: &'static str| {
        let toggling = screen.clone();
        EventHandler::new(move |()| toggling.run_action(workspace::DockAction::TogglePanelKind { kind: kind.to_owned() }.into()))
    };
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let (mixer, editor, browser, fx) = (shows("mixer"), shows("midi editor"), shows(key_bindings::command::BROWSER), shows("fx-row"));
    let inspector = shows(key_bindings::command::INSPECTOR);
    let mixer_glyph = rsx! { path { d: "M4 2.5v11M8 2.5v11M12 2.5v11M2.5 9h3M6.5 5h3M10.5 10.5h3", fill: "none", stroke: ink(mixer), stroke_width: "1.4", stroke_linecap: "round" } };
    let browser_glyph = rsx! { rect { x: "2", y: "3", width: "12", height: "10", rx: "1.5", fill: "none", stroke: ink(browser), stroke_width: "1.4" } path { d: "M6 3v10", stroke: ink(browser), stroke_width: "1.4" } };
    let fx_ink = ink(fx);
    let fx_glyph = rsx! { circle { cx: "5", cy: "8", r: "3", fill: "none", stroke: fx_ink, stroke_width: "1.4" } path { d: "M5 8l1.6-1.6", stroke: fx_ink, stroke_width: "1.4", stroke_linecap: "round" } circle { cx: "11.5", cy: "8", r: "2.2", fill: "none", stroke: fx_ink, stroke_width: "1.4" } };
    let editor_glyph = rsx! { path { d: "M3 12.5l1-3.5 6.5-6.5 2.5 2.5-6.5 6.5z M9.5 3.5l2.5 2.5", fill: "none", stroke: ink(editor), stroke_width: "1.4", stroke_linejoin: "round" } };
    let inspector_glyph = rsx! { circle { cx: "8", cy: "8", r: "5.5", fill: "none", stroke: ink(inspector), stroke_width: "1.4" } path { d: "M8 7.2v4M8 4.8v.2", stroke: ink(inspector), stroke_width: "1.6", stroke_linecap: "round" } };
    rsx! {
        div { style: "flex:none; display:flex; align-items:center; gap:6px; padding:0 8px;",
            // The left group: the browser and the Inspector, each its own (B, I).
            Pill {
                {pill_button("browser", "Browser (B)".to_owned(), browser.then_some("#3b82f6"), browser_glyph, toggle(key_bindings::command::BROWSER))}
                {pill_button("inspector", "Inspector (I)".to_owned(), inspector.then_some("#3b82f6"), inspector_glyph, toggle(key_bindings::command::INSPECTOR))}
            }
            // The bottom group: the mixer, the editor and the FX row (the owner, 2026-12-16).
            Pill {
                {pill_button("mixer", "Mixer".to_owned(), mixer.then_some("#3b82f6"), mixer_glyph, toggle("mixer"))}
                {pill_button("editor", "Editor".to_owned(), editor.then_some("#3b82f6"), editor_glyph, toggle("midi editor"))}
                {pill_button("fx", "FX".to_owned(), fx.then_some("#3b82f6"), fx_glyph, toggle("fx-row"))}
            }
        }
    }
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
    let shows = |kind: &str| dock.is_some_and(|dock| dock.shows(kind));
    let toggle = |kind: &'static str| {
        let toggling = screen.clone();
        EventHandler::new(move |()| toggling.run_action(workspace::DockAction::TogglePanelKind { kind: kind.to_owned() }.into()))
    };
    let ink = |on: bool| if on { "#ffffff" } else { INK };
    let (chart, lyrics, notes) = (shows("chart"), shows(dock::builtin::kind::LYRICS), shows("notes"));
    // The progress bar is the top edge's transport panel: shown or hidden.
    let progress = dock.is_some_and(|dock| dock.space().edges.top.shown == dock_model::dockspace::Shown::Open);
    let showing = screen.clone();
    // The dock as it is when pressed: one kept from this render may not
    // have been built yet, or be gone (#1402).
    let toggle_progress = EventHandler::new(move |()| {
        if let Some(dock) = showing.dock() {
            showing.run_action(crate::dock_actions::progress_toggled(dock.space().edges.top.shown).into());
        }
    });
    let progress_ink = ink(progress);
    let progress_glyph = rsx! { rect { x: "1.5", y: "5", width: "13", height: "6", rx: "1.5", fill: "none", stroke: progress_ink, stroke_width: "1.3" } rect { x: "3", y: "6.5", width: "5", height: "3", rx: "0.6", fill: progress_ink } };
    let chart_ink = ink(chart);
    let chart_glyph = rsx! { rect { x: "3", y: "2", width: "10", height: "12", rx: "1.5", fill: "none", stroke: chart_ink, stroke_width: "1.3" } path { d: "M5.5 5.5h5M5.5 8h5M5.5 10.5h3", stroke: chart_ink, stroke_width: "1.2", stroke_linecap: "round" } };
    let lyrics_ink = ink(lyrics);
    let lyrics_glyph = rsx! { path { d: "M3 4h10M3 7h8M3 10h10M3 13h6", fill: "none", stroke: lyrics_ink, stroke_width: "1.3", stroke_linecap: "round" } };
    let notes_ink = ink(notes);
    let notes_glyph = rsx! { path { d: "M3 2.5h7l3 3v8H3z M10 2.5v3h3 M5.5 8.5l1.5 1.5 3-3", fill: "none", stroke: notes_ink, stroke_width: "1.3", stroke_linejoin: "round", stroke_linecap: "round" } };
    rsx! {
        Pill {
            {pill_button("progress", (if progress { "Hide the progress bar" } else { "Show the progress bar" }).to_owned(), progress.then_some("#3b82f6"), progress_glyph, toggle_progress)}
            {pill_button("chart", "Chart".to_owned(), chart.then_some("#3b82f6"), chart_glyph, toggle("chart"))}
            {pill_button("lyrics", "Lyrics".to_owned(), lyrics.then_some("#3b82f6"), lyrics_glyph, toggle(dock::builtin::kind::LYRICS))}
            {pill_button("notes", "Notes: what to check, by where in the song".to_owned(), notes.then_some("#3b82f6"), notes_glyph, toggle("notes"))}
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
        EventHandler::new(move |()| running.run_action(action.clone().into()))
    };
    let back =
        rsx! { path { d: "M3.5 3.5v9M12.5 3.5 6 8l6.5 4.5z", fill: INK, stroke: INK, stroke_width: "1.4", stroke_linejoin: "round" } };
    let on =
        rsx! { path { d: "M12.5 3.5v9M3.5 3.5 10 8l-6.5 4.5z", fill: INK, stroke: INK, stroke_width: "1.4", stroke_linejoin: "round" } };
    let play_ink = if playing { "#ffffff" } else { INK };
    let play = rsx! { path { d: "M5 3.2v9.6L12.8 8z", fill: play_ink } };
    let stop = rsx! { rect { x: "4", y: "4", width: "8", height: "8", rx: "1.2", fill: INK } };
    let record_ink = if recording { "#ffffff" } else { RED };
    let record = rsx! { circle { cx: "8", cy: "8", r: if armed > 0 || recording { "4.8" } else { "4.2" }, fill: record_ink } };
    let record_title = match (recording, armed) {
        (true, _) => "Stop recording".to_owned(),
        (false, 0) => "Record (arm a track first)".to_owned(),
        (false, n) => format!("Record ({n} armed)"),
    };
    rsx! {
        div { "data-title-transport": if recording { "recording" } else if playing { "playing" } else { "stopped" }, style: "display:flex;",
            Pill {
                {pill_button("back", "Back a section (again at its start: the one before)".to_owned(), None, back, press(Press::Back))}
                {pill_button("play", (if playing { "Play again from where it started" } else { "Play" }).to_owned(), playing.then_some(GREEN), play, press(Press::Play))}
                {pill_button("stop", "Stop (the playhead stays where it stopped)".to_owned(), None, stop, run(transport::TransportAction::Stop))}
                {pill_button("record", record_title, recording.then_some(RED), record, press(Press::Record))}
                {pill_button("forward", "On to the next section".to_owned(), None, on, press(Press::Forward))}
            }
        }
    }
}

/// A group of the display: a dark well, its parts side by side.
#[component]
fn Group(mark: &'static str, #[props(default)] joined: bool, children: Element) -> Element {
    // Joined: something sits against its left edge (the loop's half pill).
    let radius = if joined { "0 9px 9px 0" } else { "9px" };
    rsx! {
        div {
            "data-title-group": "{mark}",
            style: "flex:none; height:34px; box-sizing:border-box; display:flex; align-items:stretch; border-radius:{radius}; background:{LCD}; border:1px solid {RIM}; color:{INK}; overflow:hidden;",
            onpointerdown: move |event| event.stop_propagation(),
            ondoubleclick: move |event| event.stop_propagation(),
            {children}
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
    let bar = timeline_view_model::song_lanes::bar_at(&screen.project.read().tempo, at);
    let primary = clock(prefs.primary, at, bar, rate);
    let secondary = prefs.secondary.map(|unit| clock(unit, at, bar, rate));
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
                "data-title-clock": "{primary}",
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
                if prefs.primary == TimeUnit::MeasuresBeats {
                    BarsDragged { screen: ScreenHandle(screen.clone()), at, bar }
                } else {
                    span { style: "font-size:15px; line-height:16px; font-weight:600; font-variant-numeric:tabular-nums; white-space:nowrap;", "{primary}" }
                }
                span { style: "font-size:10px; line-height:11px; color:{DIM}; font-variant-numeric:tabular-nums; white-space:nowrap;",
                    "{secondary.clone().unwrap_or_default()}"
                }
            }
            }
        }
    }
}

/// The tempo (its note value's menu on a press of the note, the BPM
/// typed) and the time signature (typed).
#[component]
fn TempoAndMeter(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let Shown {
        bpm,
        numerator,
        denominator,
        ..
    } = (screen.transport)();
    let prefs = (screen.title_prefs)();
    let (setting, metering, keying) = (screen.clone(), screen.clone(), screen.clone());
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
    let key_from = key.as_ref().map_or(0.0, |(at, _)| *at);
    // The tempo a drag started from.
    let tempo_from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(120.0f64)));
    rsx! {
        // One display, as a score's head reads: the tempo as its metronome
        // mark (the note it counts, "=", the beats a minute), then the
        // meter stacked and the key in a chip (the owner, 2026-12-15).
        Group { mark: "song",
            div {
                "data-title-note": "{prefs.note.name()}",
                title: "The note the tempo counts: press to change it",
                style: "display:flex; align-items:center; padding:0 3px 0 11px; cursor:pointer;",
                onpointerdown: move |event| event.stop_propagation(),
                onclick: {
                    let screen = screen.clone();
                    move |event: MouseEvent| {
                        event.stop_propagation();
                        toggle_menu(&screen, Menu::Note, event.client_coordinates().x);
                    }
                },
                {prefs.note.drawn(INK)}
            }
            span { style: "flex:none; align-self:center; font-size:13px; color:{FAINT}; padding:0 1px;", "=" }
            TypedFace {
                mark: "tempo",
                place: value_drag::Place::TitleTempo,
                title: "Tempo: drag it up or down (Shift: finely), or a double press types it",
                shown: format!("{:.0}", shown_bpm(bpm, prefs.note)),
                width: 44,
                px: 3.0,
                ondrag: {
                    let (dragging, from) = (screen.clone(), tempo_from.clone());
                    move |steps: Option<i32>| match steps {
                        // Pressed: from the tempo as it is.
                        None => from.set(bpm),
                        Some(steps) => {
                            let bpm = (from.get() + f64::from(steps) / prefs.note.per_quarter()).clamp(10.0, 999.0);
                            dragging.run_action(transport::TransportAction::SetTempo { bpm }.into());
                        }
                    }
                },
                ontake: move |text: String| {
                    if let Some(bpm) = typed_bpm(&text, prefs.note) {
                        setting.run_action(transport::TransportAction::SetTempo { bpm }.into());
                    }
                },
                span { style: "font-size:17px; line-height:20px; font-weight:600; font-variant-numeric:tabular-nums; color:{INK};", "{shown_bpm(bpm, prefs.note):.0}" }
            }
            Divider {}
            TypedFace {
                mark: "meter",
                title: "Time signature: type it (7/8), Enter",
                shown: format!("{numerator}/{denominator}"),
                width: 26,
                ontake: move |text: String| {
                    if let Some((numerator, denominator)) = typed_meter(&text) {
                        metering.run_action(transport::TransportAction::SetMeter { numerator, denominator }.into());
                    }
                },
                div { style: "display:flex; flex-direction:column; align-items:center; font-size:12px; line-height:12px; font-weight:800; font-variant-numeric:tabular-nums; color:{INK};",
                    span { "{numerator}" }
                    span { "{denominator}" }
                }
            }
            TypedFace {
                mark: "key",
                title: "Key: type it (F#m), Enter",
                shown: key_shown.clone(),
                width: 50,
                ontake: move |text: String| {
                    if let Some(key) = timeline_view_model::song_lanes::parse_key(&text) {
                        keying.run(timeline_view_model::song_lanes::key_change(key_from, key));
                    }
                },
                {key_face(&key_shown)}
            }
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

/// A key's face: a chip, its root and "maj" or "min" small after it; a
/// dash with none.
fn key_face(name: &str) -> Element {
    let (root, quality) = match name.strip_suffix('m') {
        Some(root) if !root.is_empty() => (root.to_owned(), "min"),
        _ if name.is_empty() => ("–".to_owned(), ""),
        _ => (name.to_owned(), "maj"),
    };
    rsx! {
        div { style: "display:flex; align-items:baseline; gap:2px; padding:1px 7px; border-radius:6px; background:{RAISED};",
            span { style: "font-size:14px; line-height:18px; font-weight:600; color:{INK};", "{root}" }
            span { style: "font-size:9px; line-height:11px; font-weight:600; letter-spacing:0.04em; color:{DIM};", "{quality}" }
        }
    }
}

/// A number dragged up and down (Logic's): a press holds the pointer
/// (the window keeps sending it a press it prevented), and each `px` it
/// moves up is a step on, down a step back, counted from the press: told
/// `None` as it's pressed, then the steps each time they change. What a
/// drag or a double click with which keys held does at its `place` is the
/// value controls' mouse map's (`value_drag`): a plain drag adjusts, Shift
/// fine-adjusts ten times slower, a double click resets or types the value,
/// each rebindable with `key_bindings.bind_mouse`.
#[component]
fn DragNumber(
    mark: &'static str,
    place: value_drag::Place,
    px: f64,
    ondrag: EventHandler<Option<i32>>,
    #[props(default)] onreset: Option<EventHandler<()>>,
    #[props(default)] ontype: Option<EventHandler<()>>,
    children: Element,
) -> Element {
    let values = try_use_context::<value_drag::ValueMap>().unwrap_or_default();
    let mut from = use_signal(|| None::<(f64, i32, value_drag::Does)>);
    let held = |modifiers: Modifiers| value_drag::Held { ctrl: modifiers.ctrl() || modifiers.meta(), shift: modifiers.shift(), alt: modifiers.alt() };
    let (pressing, double) = (values.clone(), values);
    rsx! {
        div {
            "data-title-drag": "{mark}",
            "data-mouse-place": "{place.name()}",
            // Held and locked (Blitz's, as `requestPointerLock`): its moves
            // come wherever the pointer goes, the cursor hidden and kept
            // still, so a drag goes on past the window's and the screen's
            // edges (Logic's).
            "data-pointer-capture": "",
            "data-pointer-lock": "",
            style: "display:flex; align-items:center; cursor:ns-resize;",
            onpointerdown: move |event| {
                event.prevent_default();
                event.stop_propagation();
                let Some(does) = pressing.drag(place, held(event.modifiers())) else { return };
                from.set(Some((event.client_coordinates().y, 0, does)));
                ondrag.call(None);
            },
            onpointermove: move |event| {
                let Some((y, last, does)) = *from.peek() else { return };
                let steps = value_drag::steps(y - event.client_coordinates().y, px, does);
                if steps != last {
                    from.set(Some((y, steps, does)));
                    ondrag.call(Some(steps));
                }
            },
            onpointerup: move |_| from.set(None),
            ondoubleclick: move |event| {
                event.stop_propagation();
                let asked = match double.double_click(place, held(event.modifiers())) {
                    Some(value_drag::Does::Reset) => onreset,
                    Some(value_drag::Does::TypeValue) => ontype,
                    Some(value_drag::Does::Adjust | value_drag::Does::AdjustFine) | None => None,
                };
                if let Some(asked) = asked {
                    asked.call(());
                }
            },
            {children}
        }
    }
}

/// The position as bar, beat and hundredths, each dragged (Logic's): the
/// edit cursor moves by bars, by beats (on into the next bar in its own
/// meter) or by hundredths of a beat, and the playhead with it.
#[component]
fn BarsDragged(screen: ScreenHandle, at: f64, bar: (i32, i32, f64)) -> Element {
    let screen = screen.0;
    let from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(0.0f64)));
    let (number, beat, fraction) = bar;
    let hundredths = (fraction.clamp(0.0, 0.999) * 100.0).floor() as i64;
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
    let digits = "font-size:15px; line-height:16px; font-weight:600; font-variant-numeric:tabular-nums; white-space:nowrap;";
    rsx! {
        div { style: "display:flex; align-items:center; {digits}",
            DragNumber { mark: "bar", place: value_drag::Place::TitlePosition, px: 4.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Bar), span { "{number}" } }
            span { style: "color:{DIM};", "." }
            DragNumber { mark: "beat", place: value_drag::Place::TitlePosition, px: 4.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Beat), span { "{beat}" } }
            span { style: "color:{DIM};", "." }
            DragNumber { mark: "sub", place: value_drag::Place::TitlePosition, px: 2.0, ondrag: part(timeline_view_model::song_lanes::BarPart::Sub), span { "{hundredths:02}" } }
        }
    }
}

/// A cell of the display drawn its own way, typed in where it's pressed:
/// a field over the face takes the press (it has the focus at once), the
/// face hidden while typing; Enter or leaving it takes what's typed.
#[component]
fn TypedFace(
    mark: &'static str,
    title: &'static str,
    shown: String,
    width: u32,
    ontake: EventHandler<String>,
    // Dragged (Logic's): a press holds the pointer, each `px` up a step on
    // (None as it's pressed); then a double press types it.
    #[props(default)] ondrag: Option<EventHandler<Option<i32>>>,
    /// Where it is in the value controls' mouse map, when it's dragged.
    #[props(default)] place: Option<value_drag::Place>,
    #[props(default = 3.0)] px: f64,
    children: Element,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let mut field = use_signal(|| None::<std::rc::Rc<MountedData>>);
    let mut take = move || {
        if let Some(text) = typed.peek().clone() {
            ontake.call(text);
        }
        typed.set(None);
    };
    let typing = typed().is_some();
    let value = typed().unwrap_or_else(|| shown.clone());
    let (face, ink) = if typing { ("hidden", INK) } else { ("visible", "transparent") };
    // Dragged, the field takes no press until a double press asks to type.
    let field_presses = if ondrag.is_some() && !typing { "none" } else { "auto" };
    let start_typing = {
        let shown = shown.clone();
        move || {
            typed.set(Some(shown.clone()));
            if let Some(field) = field.peek().clone() {
                spawn(async move {
                    let _ = field.set_focus(true).await;
                });
            }
        }
    };
    rsx! {
        div { "data-title-typed": "{mark}", title: "{title}", style: "position:relative; flex:none; width:{width}px; display:flex; align-items:center; justify-content:center; padding:0 8px;",
            onpointerdown: move |event| event.stop_propagation(),
            if let (Some(ondrag), Some(place)) = (ondrag, place) {
                DragNumber { mark, place, px, ondrag, ontype: EventHandler::new({
                    let mut start_typing = start_typing.clone();
                    move |()| start_typing()
                }),
                    div { style: "visibility:{face}; display:flex; align-items:center; justify-content:center;", {children} }
                }
            } else {
                div { style: "visibility:{face}; display:flex; align-items:center; justify-content:center; pointer-events:none;", {children} }
            }
            input {
                onmounted: move |event| field.set(Some(event.data())),
                r#type: "text",
                value: "{value}",
                style: "position:absolute; inset:0; width:100%; height:100%; padding:0; border:none; background:transparent; color:{ink}; caret-color:{INK}; \
                        font-size:15px; font-weight:600; text-align:center; font-variant-numeric:tabular-nums; cursor:text; pointer-events:{field_presses};",
                onfocus: move |_| {
                    if typed.peek().is_none() {
                        typed.set(Some(shown.clone()));
                    }
                },
                oninput: move |event| typed.set(Some(event.value())),
                onkeydown: move |event| {
                    if event.key().to_string() == "Enter" {
                        take();
                    }
                },
                onblur: move |_| take(),
            }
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
/// back to its own speed) and the project's timebase (its menu on a press),
/// together at the bar's right: how the song's time runs.
#[component]
fn RateAndTimebase(screen: ScreenHandle) -> Element {
    let screen = screen.0;
    let timebase = screen.project.read().timebases.project;
    let rate = (screen.transport)().play_rate;
    let from = use_hook(|| std::rc::Rc::new(std::cell::Cell::new(1.0f64)));
    let (turning, resetting) = (screen.clone(), screen.clone());
    let angle = rate_angle(rate).to_radians();
    let (tip_x, tip_y) = (8.0 + 5.0 * angle.sin(), 8.0 - 5.0 * angle.cos());
    let lit = if (rate - 1.0).abs() > 1e-6 { YELLOW } else { INK };
    rsx! {
        Group { mark: "rate",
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

#[component]
fn Divider() -> Element {
    rsx! { div { style: "flex:none; width:1px; margin:7px 0; background:{RIM};" } }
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
            rows.extend(TimeUnit::ALL.into_iter().map(|unit| {
                item(
                    unit.name(),
                    now.primary == unit,
                    Some(EventHandler::new(move |()| prefs.write().primary = unit)),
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
            let pre_roll = screen.project.read().recording.pre_roll.clone();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_says_measures_beats_as_reaper_does() {
        // 120 bpm, 4/4: a beat is 0.5 s, a bar 2 s.
        assert_eq!(clock(TimeUnit::MeasuresBeats, 0.0, (1, 1, 0.0), 48_000), "1.1.00");
        assert_eq!(clock(TimeUnit::MeasuresBeats, 6.25, (4, 1, 0.5), 48_000), "4.1.50");
        assert_eq!(
            clock(TimeUnit::MeasuresBeats, 30.0, (17, 5, 0.0), 48_000),
            "17.5.00",
            "a 5/4 bar counts to 5"
        );
        assert_eq!(clock(TimeUnit::MinutesSeconds, 66.5, (1, 1, 0.0), 48_000), "1:06.500");
        assert_eq!(clock(TimeUnit::Seconds, 6.0, (1, 1, 0.0), 48_000), "6.000");
        assert_eq!(clock(TimeUnit::Samples, 1.0, (1, 1, 0.0), 48_000), "48000");
        assert_eq!(clock(TimeUnit::Frames, 61.5, (1, 1, 0.0), 48_000), "0:01:01:15");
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

    #[test]
    fn a_tempo_is_shown_and_typed_in_its_note() {
        assert_eq!(shown_bpm(120.0, NoteValue::Eighth), 240.0);
        assert_eq!(typed_bpm("240", NoteValue::Eighth), Some(120.0));
        assert_eq!(typed_bpm("90", NoteValue::DottedQuarter), Some(135.0));
        assert_eq!(typed_bpm("fast", NoteValue::Quarter), None);
        assert_eq!(typed_bpm("900", NoteValue::Quarter), None);
    }

    #[test]
    fn a_time_signature_is_typed_as_top_over_bottom() {
        assert_eq!(typed_meter("7/8"), Some((7, 8)));
        assert_eq!(typed_meter(" 4 / 4 "), Some((4, 4)));
        assert_eq!(typed_meter("4/3"), None);
        assert_eq!(typed_meter("four"), None);
    }
}
