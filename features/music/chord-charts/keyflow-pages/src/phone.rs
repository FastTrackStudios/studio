//! The phone's arrangement ([`crate::arrangement`]): the shell's own phone
//! form. Its compact top bar (back to Home, the chart's title, Undo and
//! Redo), the foot's tab pill and round button (what they are and do is
//! [`crate::navigation`], their drawing the window's), and here the sheet
//! over the chart: the palette, the Text or the Info, one at a time, in the
//! shell's look, its handle and its detents. The shell's own sheet is
//! modal (a scrim over the whole window, the foot and the chart with it),
//! and a palette press must show its result on the beat selected above it,
//! so this one stands in the page, over the chart's foot.
//!
//! Every button is an [`Action`] of the list, as the toolbar's and the
//! palette's are.

use app_frame::look::{DIM, INK, RIM};
use app_frame::slots::SlotAction;
use app_frame::song::{NoteValue, shown_bpm, typed_bpm, typed_meter};
use app_shell::gestures::{Detent, Settle};
use app_shell::ui::{Icon, IconView, TopBar, icons};
use dioxus::prelude::*;

use crate::actions::{Action, InputMode, SpaceId};
use crate::arrangement::{self, Arrangement, Sheet, TOUCH};
use crate::navigation;
use crate::parts;
use crate::state::Keyflow;
use crate::theory::shown;

impl Keyflow {
    /// How the window is arranged now: by the width it was last measured at.
    #[must_use]
    pub fn arrangement(&self) -> Arrangement {
        Arrangement::of(*self.viewport.read())
    }

    /// The window measured at `width` by `height` (logical px): kept when
    /// it's changed by a pixel or more, so the arrangement follows it.
    pub fn measured(self, width: f64, height: f64) {
        if width <= 0.0 || height <= 0.0 {
            return;
        }
        let mut viewport = self.viewport;
        let changed = viewport
            .peek()
            .is_none_or(|(w, h)| (w - width).abs() >= 1.0 || (h - height).abs() >= 1.0);
        if changed {
            viewport.set(Some((width, height)));
        }
    }

    /// Whether it's a phone's.
    #[must_use]
    pub fn phone(&self) -> bool {
        self.arrangement() == Arrangement::Phone
    }

    /// Whether it's a phone held on its side: wide, and too low for rows of keys.
    #[must_use]
    pub fn sideways(&self) -> bool {
        self.phone() && (*self.viewport.read()).is_some_and(|(width, height)| arrangement::on_its_side(width, height))
    }

    /// Whether a phone shows the chart alone: no bar of the window's, its
    /// progress over it and the transport under it.
    #[must_use]
    pub fn chart_only(&self) -> bool {
        self.phone()
            && (self.bare)()
            && (self.touch)().pane.is_none()
            && self.space() == SpaceId::Chart
            && (self.sheet)().is_none()
            && self.pages_turn()
    }

    /// Whether a phone's chart is one to read page by page: it has bars, and
    /// is no snippet.
    fn pages_turn(&self) -> bool {
        !self.chart.read().snippet && self.last_page.read().sections.iter().any(|section| !section.bars.is_empty())
    }

    /// How tall a view a phone's pages are made for, px: the room the chart
    /// alone has, kept while the bars are round it, so that showing them
    /// never lays the music out again.
    #[must_use]
    pub fn page_height(&self) -> Option<f64> {
        let (width, height) = (*self.viewport.read()).filter(|_| self.phone() && self.pages_turn())?;
        let measured = (*self.stage.read()).filter(|(at, _)| (at - width).abs() < 1.0);
        let rows = PROGRESS_ROW + TRANSPORT_ROW + if self.sideways() { 0.0 } else { TOP_ROW };
        Some(measured.map_or(height - rows, |(_, height)| height))
    }

    /// Whether a phone held upright has the chart's own top bar over it: where
    /// the song is, and the pencil, alike while it's read and edited.
    #[must_use]
    pub fn chart_top(&self) -> bool {
        self.phone() && !self.sideways() && (self.chart_only() || self.touch_pane().is_some())
    }

    /// Whether the song's progress is over a phone's chart: always held
    /// upright, so the chart stays put as what is round it changes, but
    /// under a sheet, and edited where it would leave the chart no room.
    #[must_use]
    pub fn progress_over(&self) -> bool {
        let tall = || (*self.viewport.read()).is_some_and(|(_, height)| height >= ROOM_FOR_PROGRESS);
        self.chart_only()
            || (self.phone()
                && !self.sideways()
                && self.space() == SpaceId::Chart
                && (self.sheet)().is_none()
                && self.pages_turn()
                && (self.touch_pane().is_none() || tall()))
    }

    /// Whether a tap on the chart shows and hides the window's bars: with no
    /// sheet over it, and no notes going in.
    #[must_use]
    pub fn taps_toggle(&self) -> bool {
        self.phone()
            && (self.sheet)().is_none()
            && (self.touch)().pane.is_none()
            && self.pages_turn()
            && !self.page.read().input.mode.is_input()
    }

    /// The width the engraved chart has, px: the window's less the sidebars
    /// shown; none while the window isn't measured (the page at 100%).
    #[must_use]
    pub fn chart_room(&self) -> Option<f32> {
        let (width, height) = (*self.viewport.read())?;
        let layout = self.spaces.read().current().layout;
        Some(match Arrangement::of(Some((width, height))) {
            Arrangement::Phone => width as f32,
            Arrangement::Docked => arrangement::chart_width(&self.fitted(layout, width), width) as f32,
        })
    }

    /// `layout` as a docked window `width` px wide shows it.
    fn fitted(&self, layout: app_frame::slots::Layout, width: f64) -> app_frame::slots::Layout {
        let by_finger = (self.touch)().clears && self.space() == SpaceId::Chart;
        let docked = arrangement::docked(layout, width);
        if by_finger { arrangement::by_finger(docked, width) } else { docked }
    }

    /// The layout as shown: a phone's is the centre alone (its panels are
    /// sheets, its bars its own), a docked one's fits the width.
    #[must_use]
    pub fn shown_layout(&self) -> app_frame::slots::Layout {
        let layout = self.spaces.read().current().layout;
        match (*self.viewport.read(), self.arrangement()) {
            (Some((width, height)), Arrangement::Docked) => arrangement::for_height(self.fitted(layout, width), height),
            (_, Arrangement::Phone) => app_frame::slots::Layout::CENTRE_ONLY,
            (None, Arrangement::Docked) => layout,
        }
    }

    /// A panel's action ([`Action::Palette`], [`Action::TextPanel`],
    /// [`Action::Inspector`]): on a phone the sheet of that panel, in the
    /// others' place; docked, the sidebar, the other giving way when the two
    /// don't fit. The reason, when it couldn't be done.
    pub(crate) fn show_panel(mut self, action: Action, slots: SlotAction) -> Option<String> {
        if self.phone() {
            // A panel is over the chart: from Home, the chart first.
            if let Err(why) = self.some_chart() {
                return Some(why);
            }
            self.go(SpaceId::Chart);
            let open = *self.sheet.peek();
            self.sheet.set(arrangement::sheet_after(open, action));
            self.bare.set(false);
            return None;
        }
        // The palette a finger put away, asked for: back, as it was.
        if action == Action::Palette && !self.shown_layout().left.shown && self.touch.peek().clears {
            self.touch.with_mut(|touch| touch.clears = false);
            if self.shown_layout().left.shown {
                return None;
            }
        }
        let registry = parts::registry();
        let width = (*self.viewport.peek()).map(|(width, _)| width);
        let Some(width) = width else {
            return self.spaces.write().apply(slots, &registry).err().map(|why| why.to_string());
        };
        let mut spaces = self.spaces.write();
        for before in arrangement::before_panel(spaces.current().layout, width) {
            if let Err(why) = spaces.apply(before, &registry) {
                return Some(why.to_string());
            }
        }
        if let Err(why) = spaces.apply(slots, &registry) {
            return Some(why.to_string());
        }
        let after = arrangement::slot_of(slots).and_then(|slot| arrangement::after_panel(spaces.current().layout, slot, width));
        after
            .and_then(|after| spaces.apply(after, &registry).err())
            .map(|why| why.to_string())
    }
}

/// The rows over and under the chart alone, px, less the screen's own insets:
/// the first as tall as the shell's top bar, so the chart stays put as they
/// change places.
const TOP_ROW: f64 = 45.0;
const PROGRESS_ROW: f64 = 45.0;
const TRANSPORT_ROW: f64 = 52.0;

/// The least height of a window whose chart keeps its progress while it's
/// edited, px: a keyboard up leaves less.
const ROOM_FOR_PROGRESS: f64 = 640.0;

/// Over the chart: Session's song progress bar, its sections tapped or
/// dragged along to go there; `first` in the window, clear of a notch.
#[component]
fn SongProgress(first: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let song = use_memo(move || {
        crate::playback::song_of(&keyflow.chart.read())
            .map(std::borrow::Cow::into_owned)
            .unwrap_or_default()
    });
    let at = use_memo(move || keyflow.at() as f32);
    let wide = (*keyflow.viewport.peek()).map(|(width, _)| width - 16.0);
    // Written twice, for a renderer that can't read `env()`.
    let clear = if first {
        format!("padding-top:calc(env(safe-area-inset-top, 0px) + 4px); height:calc(env(safe-area-inset-top, 0px) + {PROGRESS_ROW}px);")
    } else {
        String::new()
    };
    rsx! {
        div {
            "data-phone": "progress",
            style: "flex:none; box-sizing:border-box; padding:4px 8px 0; height:{PROGRESS_ROW}px; {clear}",
            progress_view::ProgressBar {
                project: song,
                playhead: at,
                on_seek: move |seconds: f64| keyflow.seek(seconds),
                height: "2.25rem",
                compact: true,
                expected_width: wide,
            }
        }
    }
}

/// Where the song is: its bar, how fast it's practised, its time. Pressed,
/// what it's practised with shows and hides. `inline`: in one line.
#[component]
fn Position(inline: bool) -> Element {
    let keyflow: Keyflow = use_context();
    let at = navigation::position(&keyflow.last_page.read(), keyflow.at());
    // Before its first bar it's counted in.
    let bar = match at.bar {
        Some(bar) => keyflow.last_page.read().called(bar),
        None if at.counting_in => "Count-in".to_owned(),
        None => "Bar –".to_owned(),
    };
    let mut practising = keyflow.practising;
    let practice = keyflow.practice();
    let slower = if practice.speed == 1.0 {
        String::new()
    } else {
        format!(" · {:.0}%", practice.speed * 100.0)
    };
    let (lines, size) = if inline {
        ("align-items:center; gap:10px;", 16)
    } else {
        ("flex-direction:column; justify-content:center;", 13)
    };
    rsx! {
        div {
            "data-phone": "practising",
            role: "button",
            "aria-label": "Practise: speed, loop and click",
            style: "flex:1 1 0; min-width:0; overflow:hidden; min-height:{TOUCH}px; display:flex; {lines} font-size:{size}px; line-height:1.25; white-space:nowrap; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| practising.toggle(),
            div { style: "display:flex; align-items:center; gap:5px; font-weight:700;",
                "{bar}{slower}"
                if practice.looped.is_some() {
                    IconView { icon: navigation::ROUND, size: 13.0 }
                }
            }
            div { style: "color:var(--as-muted); font-variant-numeric:tabular-nums;", "{at.at} / {at.of}" }
        }
    }
}

/// Play, or Stop while it plays.
#[component]
fn PlayButton() -> Element {
    let keyflow: Keyflow = use_context();
    let playing = use_memo(move || (keyflow.playhead)() >= 0.0);
    let round = navigation::round(SpaceId::Chart, playing(), keyflow.player.read().is_some());
    rsx! {
        if let Some(round) = round {
            TopButton { mark: "play", action: round.action(), icon: round.icon(), label: round.action().label() }
        }
    }
}

/// Over a phone's chart held upright, read or edited: back, where the song
/// is, and the pencil, lit while its keys are up. The transport is under
/// the keys then, so Play is here.
#[component]
fn ChartTop() -> Element {
    let keyflow: Keyflow = use_context();
    let back = navigation::back(SpaceId::Chart, keyflow.in_set().is_some());
    rsx! {
        div {
            "data-phone": "chart-top",
            style: "flex:none; box-sizing:border-box; display:flex; align-items:center; gap:2px; padding:0 8px; height:{TOP_ROW}px; padding-top:env(safe-area-inset-top, 0px); height:calc(env(safe-area-inset-top, 0px) + {TOP_ROW}px);",
            if let Some(back) = back {
                TopButton { mark: "back", action: back, icon: icons::ARROW_LEFT, label: format!("Back to {}", back.label()) }
            }
            Position { inline: true }
            if keyflow.touch_pane().is_some() {
                PlayButton {}
            }
            EditButton {}
        }
    }
}

/// Under the chart alone: the section before, Play or Stop and the next
/// section, the pen, and the window's bars back; clear of a home indicator.
/// On its side there is no bar over the chart: where the song is and the
/// pencil are here.
#[component]
fn Transport() -> Element {
    let keyflow: Keyflow = use_context();
    let sideways = keyflow.sideways();
    rsx! {
        div {
            "data-phone": "transport-row",
            style: "position:relative; flex:none; box-sizing:border-box; display:flex; align-items:center; padding:0 8px; border-top:1px solid var(--as-border); \
                    height:{TRANSPORT_ROW}px; height:calc(env(safe-area-inset-bottom, 0px) + {TRANSPORT_ROW}px); padding-bottom:env(safe-area-inset-bottom, 0px);",
            if sideways {
                div { style: "flex:none; width:8px;" }
                Position { inline: false }
            } else {
                div { style: "flex:1 1 0;" }
            }
            div { style: "flex:none; display:flex; align-items:center; gap:16px;",
                TopButton { mark: "previous", action: Action::PreviousSection, icon: navigation::PREVIOUS, label: "Previous section" }
                PlayButton {}
                TopButton { mark: "next", action: Action::NextSection, icon: navigation::NEXT, label: "Next section" }
            }
            div { style: "flex:1 1 0; display:flex; justify-content:flex-end;",
                if sideways {
                    EditButton {}
                }
                TopButton { mark: "pen", action: Action::Annotate, icon: navigation::SCRIBBLE, label: Action::Annotate.label() }
                TopButton { mark: "bars", action: Action::ChartOnly, icon: icons::MORE, label: "Show everything" }
            }
        }
    }
}

/// The shell's compact top bar: on a chart, back to Home, its title, Undo
/// and Redo; on Home, the app's name.
#[component]
pub fn PhoneTop() -> Element {
    rsx! {
        TopBar { lead: rsx! { Lead {} }, phone_actions: rsx! { Actions {} } }
    }
}

/// Back (a chart's) and the title.
#[component]
fn Lead() -> Element {
    let keyflow: Keyflow = use_context();
    let space = keyflow.space();
    let title = navigation::title(space, &keyflow.last_page.read().title);
    let title = if space == SpaceId::Chart {
        (keyflow.shown_for)().titled(&title)
    } else {
        title
    };
    rsx! {
        div { style: "display:flex; align-items:center; gap:2px; min-width:0;",
            if let Some(back) = navigation::back(space, keyflow.in_set().is_some()) {
                TopButton { mark: "back", action: back, icon: icons::ARROW_LEFT, label: format!("Back to {}", back.label()) }
            }
            span { "data-phone": "title", style: "min-width:0; padding:0 6px; font-size:17px; font-weight:700; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{title}" }
        }
    }
}

/// The bar's actions: Undo and Redo, on a chart; on Home, Import, Paste and Settings (where the
/// app has any).
#[component]
fn Actions() -> Element {
    let keyflow: Keyflow = use_context();
    let actions = navigation::top_actions(keyflow.space());
    rsx! {
        if keyflow.space() == SpaceId::Chart && (keyflow.touch)().pane.is_none() {
            EditButton {}
        }
        for action in actions.iter().copied() {
            {
                let (mark, icon) = if action == Action::Undo { ("undo", navigation::UNDO) } else { ("redo", navigation::REDO) };
                rsx! { TopButton { key: "{action.id()}", mark, action, icon, label: action.label() } }
            }
        }
        if keyflow.space() == SpaceId::Home {
            crate::import::ImportButton { touch: true }
            crate::paste::PasteButton { touch: true }
            telemetry_view::SettingsButton { width: TOUCH, height: TOUCH }
        }
    }
}

/// Into editing by finger and out again: lit while its keys are up.
#[component]
fn EditButton() -> Element {
    let keyflow: Keyflow = use_context();
    let on = keyflow.touch_pane().is_some();
    let (ground, ink) = if on {
        (parts::ACCENT, "#ffffff")
    } else {
        ("transparent", "var(--as-text)")
    };
    rsx! {
        div {
            "data-phone": "edit",
            role: "button",
            "aria-label": "Edit the chart",
            "aria-pressed": "{on}",
            "data-lit": "{on}",
            style: "flex:none; width:{TOUCH}px; height:{TOUCH}px; box-sizing:border-box; display:flex; align-items:center; justify-content:center; border-radius:{TOUCH / 2.0}px; background:{ground}; background-clip:content-box; padding:3px; color:{ink}; cursor:pointer; touch-action:manipulation;",
            onclick: move |_| {
                if on {
                    keyflow.touch_done();
                } else {
                    keyflow.edit_by_touch(crate::touch_edit::Pane::Select);
                }
            },
            IconView { icon: navigation::PEN, size: 20.0 }
        }
    }
}

/// A button of the top bar, drawn as the shell's are (its icon, 20 px) in a
/// target a thumb finds ([`TOUCH`] px; the shell's own bar buttons are 28).
#[component]
fn TopButton(mark: &'static str, action: Action, icon: Icon, label: String) -> Element {
    let keyflow: Keyflow = use_context();
    let title = action.tip(&label);
    rsx! {
        div {
            "data-phone": "{mark}",
            "data-action": "{action.id()}",
            role: "button",
            title: "{title}",
            "aria-label": "{label}",
            style: "flex:none; width:{TOUCH}px; height:{TOUCH}px; box-sizing:border-box; display:flex; align-items:center; justify-content:center; border-radius:{TOUCH / 2.0}px; color:var(--as-text); cursor:pointer; touch-action:manipulation;",
            onclick: move |_| keyflow.run(action),
            IconView { icon, size: 20.0 }
        }
    }
}

/// A part drawn in a scope of its own: swapped for another, its state goes
/// with it (the frame's own `PartHere`, for a sheet).
#[component]
fn SheetPart(part: app_frame::slots::Part) -> Element {
    (part.draw)()
}

/// How the sheet is named for a test or an agent.
fn detent_name(detent: Detent) -> &'static str {
    match detent {
        Detent::Fit => "fit",
        Detent::Medium => "medium",
        Detent::Large => "large",
    }
}

/// The sheet over the foot of the chart, in the shell's look: its handle
/// (dragged between detents, or down and away), its title, then the panel's
/// part. `area`: the room between the top bar and the foot, px.
#[component]
pub fn SheetOver(sheet: Sheet, area: f64) -> Element {
    let keyflow: Keyflow = use_context();
    let registry = parts::registry();
    let Some(part) = registry.get(sheet.part()).copied() else {
        return rsx! {};
    };
    let mut detent = use_signal(|| Detent::Medium);
    // Where the finger went down, and how far it's gone (down positive).
    let mut drag = use_signal(|| None::<(f64, f64)>);
    // Typed in, with the keyboard up: the text has all the room there is.
    let mut field_focused = use_signal(|| false);
    let written = match sheet {
        Sheet::Text => (keyflow.text_focused)(),
        Sheet::Inspector => field_focused(),
        Sheet::Palette => false,
    };
    let typing = written && arrangement::is_short(area);
    let height = match drag() {
        None if typing => area,
        Some((_, dy)) => arrangement::sheet_dragged(detent(), dy, area),
        None => arrangement::sheet_height(detent(), area),
    };
    let transition = if drag().is_some() {
        "none"
    } else {
        "height 0.26s cubic-bezier(0.2, 0.8, 0.2, 1)"
    };
    // The input modes need a row, and stand beside the title in it. A sheet with
    // nothing to put there has its handle alone: the lit tab under it is its name.
    let titled = sheet == Sheet::Palette;
    let mut let_go = move |event: &PointerEvent| {
        let Some((from, _)) = drag.take() else { return };
        let dy = event.client_coordinates().y - from;
        match arrangement::sheet_settled(detent(), dy, area) {
            Settle::Dismiss => keyflow.run(Action::CloseSheet),
            Settle::Stay(next) => detent.set(next),
        }
    };
    rsx! {
        div {
            "data-sheet": "{sheet.part()}",
            "data-detent": "{detent_name(detent())}",
            "data-typing": "{typing}",
            role: "dialog",
            style: "position:relative; z-index:2; flex:none; height:{height}px; box-sizing:border-box; display:flex; flex-direction:column; min-height:0; background:var(--as-surface); border-top:1px solid var(--as-border); \
                    border-radius:20px 20px 0 0; box-shadow:0 -16px 48px rgba(0, 0, 0, 0.5); transition:{transition}; overflow:hidden;",
            onpointermove: move |event| {
                if let Some((from, _)) = drag() {
                    drag.set(Some((from, event.client_coordinates().y - from)));
                }
            },
            onpointerup: move |event| let_go(&event),
            onpointercancel: move |event| let_go(&event),
            // The handle is the grip and the title, the whole width of them; the input
            // modes stand over it, beside it in the page, so a press there is a button's.
            div { style: "position:relative; flex:none;",
                div {
                    "data-sheet-handle": "",
                    aria_label: "{sheet.title()}",
                    style: "padding-top:4px; min-height:24px; box-sizing:border-box; touch-action:none; cursor:grab;",
                    onpointerdown: move |event| {
                        event.stop_propagation();
                        drag.set(Some((event.client_coordinates().y, 0.0)));
                    },
                    div { style: "width:36px; height:5px; border-radius:3px; background:var(--as-border); margin:4px auto 7px;" }
                    if titled {
                        div { style: "display:flex; align-items:center; min-height:{TOUCH}px; padding:2px 16px 8px 16px; font-size:17px; font-weight:700; white-space:nowrap; overflow:hidden;", "{sheet.title()}" }
                    }
                }
                if titled {
                    div { style: "position:absolute; right:16px; bottom:8px;", InputModes {} }
                }
            }
            div {
                style: "flex:1 1 0; min-height:0; display:flex; flex-direction:column;",
                onfocusin: move |_| field_focused.set(true),
                onfocusout: move |_| field_focused.set(false),
                SheetPart { key: "{part.id}", part }
            }
        }
    }
}

/// How notes go in (Text, Note, Duration): three segments in the Palette's
/// header, one lit.
#[component]
fn InputModes() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.page.read().clone();
    rsx! {
        div {
            "data-phone": "input-modes",
            style: "flex:none; display:flex; padding:2px; border-radius:12px; background:var(--as-bg); border:1px solid var(--as-border);",
            for each in InputMode::SHOWN {
                {
                    let lit = crate::palette::lit(Action::Input(each), &page, &[]);
                    let (bg, ink) = if lit { ("var(--as-accent)", "#ffffff") } else { ("transparent", "var(--as-muted)") };
                    let action = Action::Input(each);
                    rsx! {
                        div {
                            key: "{each.name()}",
                            "data-phone": "input",
                            "data-action": "{action.id()}",
                            "data-lit": "{lit}",
                            role: "button",
                            title: action.tip(&action.label()),
                            style: "height:{TOUCH}px; min-width:{TOUCH + 8.0}px; box-sizing:border-box; padding:0 10px; display:flex; align-items:center; justify-content:center; border-radius:10px; background:{bg}; color:{ink}; font-size:13px; font-weight:650; cursor:pointer; touch-action:manipulation;",
                            onclick: move |_| keyflow.run(action),
                            "{each.name()}"
                        }
                    }
                }
            }
        }
    }
}

/// The transport over the foot's pill while it plays: where the playhead is,
/// by bar and time, and how far through the chart.
#[component]
pub fn Playing() -> Element {
    let keyflow: Keyflow = use_context();
    let at = navigation::position(&keyflow.last_page.read(), (keyflow.playhead)().max(0.0));
    let bar = at
        .bar
        .map_or_else(|| "Bar –".to_owned(), |bar| keyflow.last_page.read().called(bar));
    let width = at.fraction * 100.0;
    rsx! {
        div { "data-phone": "transport", style: "padding:10px 14px 0;",
            div { style: "display:flex; align-items:baseline; gap:10px; font-size:14px;",
                span { style: "font-weight:700;", "Playing" }
                span { style: "flex:1 1 0; color:var(--as-muted);", "{bar}" }
                span { style: "color:var(--as-muted); font-variant-numeric:tabular-nums;", "{at.at} / {at.of}" }
            }
            div { style: "margin-top:8px; height:3px; border-radius:2px; background:var(--as-border);",
                div { style: "width:{width}%; height:3px; border-radius:2px; background:var(--as-accent);" }
            }
            div { style: "height:10px;" }
        }
    }
}

/// The phone's chart column: the chart (or Home) and the sheet over its
/// foot. The chart gives up the sheet's height, so its selected beat stays
/// in sight above it, undimmed and tappable.
#[component]
pub fn PhoneColumn(children: Element) -> Element {
    let keyflow: Keyflow = use_context();
    let mut area = use_signal(|| 0.0_f64);
    let sheet = (keyflow.sheet)().filter(|_| keyflow.space() == SpaceId::Chart);
    let only = keyflow.chart_only();
    // Told when it starts and stops, not at every tick of the playhead.
    let playing = use_memo(move || (keyflow.playhead)() >= 0.0);
    // The room changed under the Text sheet (a keyboard came up): the
    // caret's line is brought into view, in a browser, where the editor's
    // text is the page's own to scroll.
    #[cfg(target_arch = "wasm32")]
    use_effect(move || {
        let (_room, _typing, open) = (area(), (keyflow.text_focused)(), (keyflow.sheet)());
        if open == Some(Sheet::Text) {
            // The sheet's height is animated: as it starts, and once it has settled.
            spawn(async move {
                for wait in [80, 280] {
                    futures_timer::Delay::new(std::time::Duration::from_millis(wait)).await;
                    let _ = document::eval(CARET_IN_VIEW).await;
                }
            });
        }
    });
    // The room under the chart changed (a sheet opened, a keyboard came up)
    // or the selection moved: the selected beat is kept in sight above the
    // sheet. A sheet's height is animated, so once as it starts and once
    // when it has settled.
    #[cfg(target_arch = "wasm32")]
    use_effect(move || {
        let _ = (area(), keyflow.page.read().selected);
        if (keyflow.sheet)().is_none() {
            return;
        }
        spawn(async move {
            for wait in [60, 280] {
                futures_timer::Delay::new(std::time::Duration::from_millis(wait)).await;
                let _ = document::eval(SELECTED_IN_VIEW).await;
            }
        });
    });
    rsx! {
        div {
            "data-phone": "column",
            style: "position:absolute; inset:0; display:flex; flex-direction:column; min-height:0; overflow:clip; background:var(--as-bg);",
            onresize: move |event: ResizeEvent| {
                if let Ok(size) = event.get_content_box_size()
                    && (size.height - area.peek().to_owned()).abs() >= 1.0
                {
                    area.set(size.height);
                }
            },
            if keyflow.chart_top() {
                ChartTop {}
            }
            if keyflow.progress_over() {
                SongProgress { first: keyflow.sideways() }
            }
            // Clipped: the chart is only what's above the sheet.
            div {
                style: "position:relative; flex:1 1 0; min-height:0; overflow:clip;",
                onresize: move |event: ResizeEvent| {
                    let Ok(size) = event.get_content_box_size() else { return };
                    let mut stage = keyflow.stage;
                    let now = (size.width, size.height);
                    let changed = stage.peek().is_none_or(|(w, h)| (w - now.0).abs() >= 1.0 || (h - now.1).abs() >= 1.0);
                    if changed && keyflow.chart_only() {
                        stage.set(Some(now));
                    }
                },
                {children}
            }
            // In full while the chart is bare; under a sheet the chart's line has it in short.
            // Over a chart alone they lie on its foot, and take none of its room.
            div { style: if only { "position:relative; flex:none; height:0; z-index:2;" } else { "flex:none;" },
                div { style: if only { "position:absolute; left:0; right:0; bottom:0;" } else { "" },
                    // Practising: its speed, loop and click, over whatever is said at the chart's foot.
                    if only && keyflow.annotating().is_some() {
                        div { style: "padding:8px 0;", crate::annotate::PenTools { stacked: true } }
                    } else if only && (keyflow.practising)() {
                        div { "data-phone": "practise", style: "display:flex; justify-content:center; padding:8px; pointer-events:none;",
                            div { style: "pointer-events:auto; background:var(--as-bg); border-radius:25px;", crate::practise::PractisePill { tall: true } }
                        }
                    }
                    if keyflow.space() == SpaceId::Chart && sheet.is_none() && keyflow.touch_pane().is_none() {
                        crate::notes::PhoneSaveNote {}
                    }
                    if keyflow.space() == SpaceId::Chart {
                        crate::notes::DocumentNote {}
                    }
                    if keyflow.touch_pane().is_none() {
                        Said {}
                    }
                }
            }
            // The way through its set, while it isn't playing.
            if only && !playing() && keyflow.in_set().is_some() {
                div { style: "flex:none; padding:0 8px; background:var(--as-bg); border-top:1px solid var(--as-border);", crate::setlists::SetStrip { touch: true } }
            }
            if only {
                Transport {}
            }
            if let Some(sheet) = sheet {
                // One sheet's scope each: Palette's hooks are not Text's.
                SheetOver { key: "{sheet.part()}", sheet, area: area() }
            }
        }
    }
}

/// What the last action refused or has to say (the status line's, which a
/// phone has none of): over the sheet's top, so a press's answer is seen.
#[component]
pub(crate) fn Said() -> Element {
    let keyflow: Keyflow = use_context();
    let said = keyflow.said.read().clone();
    let note = keyflow.note.read().clone();
    let (words, ink) = match (said, note) {
        (Some(said), _) => (said, "#FD7273"),
        (None, Some(note)) => (note, "var(--as-text)"),
        (None, None) => return rsx! {},
    };
    rsx! {
        div { "data-phone-said": "", style: "position:relative; z-index:2; flex:none; padding:8px 16px; background:var(--as-surface); border-top:1px solid var(--as-border); color:{ink}; font-size:13px; line-height:1.3;", "{words}" }
    }
}

/// Scrolls the chart so the selected beat is in view above the sheet: run
/// when the room under the chart changes or the selection moves.
#[cfg(target_arch = "wasm32")]
const SELECTED_IN_VIEW: &str = "
    const mark = document.querySelector('[data-mark^=\"selected\"]');
    let box = document.querySelector('[data-engraved-press]');
    while (box && !(box.scrollHeight > box.clientHeight + 2 && /auto|scroll/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
    if (mark && box) {
        const view = box.getBoundingClientRect();
        const at = mark.getBoundingClientRect();
        if (at.bottom > view.bottom - 8 || at.top < view.top + 8) {
            box.scrollTop += (at.top + at.bottom) / 2 - (view.top + view.bottom) / 2;
        }
    }
";

/// Scrolls the Text panel's editor so the caret's line is in view: run when
/// its room changes (the window made shorter by a keyboard).
#[cfg(target_arch = "wasm32")]
const CARET_IN_VIEW: &str = "
    const caret = getSelection();
    const root = document.querySelector('[data-panel=\"text\"]');
    if (caret && caret.rangeCount && root && root.contains(caret.anchorNode)) {
        const line = caret.getRangeAt(0).getClientRects()[0];
        let box = caret.anchorNode.nodeType === 1 ? caret.anchorNode : caret.anchorNode.parentElement;
        while (box && box !== root && !(box.scrollHeight > box.clientHeight + 2 && /auto|scroll|hidden/.test(getComputedStyle(box).overflowY))) box = box.parentElement;
        if (line && box && box !== root) {
            const view = box.getBoundingClientRect();
            if (line.bottom > view.bottom - 8) box.scrollTop += line.bottom - view.bottom + 8;
            else if (line.top < view.top + 8) box.scrollTop -= view.top - line.top + 8;
        }
    }
";

/// One line of the chart's song display, typed on a phone: Enter or leaving
/// the field writes it; nothing typed changes nothing.
#[component]
fn SongInput(
    mark: &'static str,
    label: &'static str,
    /// The note a tempo counts, drawn after the label.
    note: Option<NoteValue>,
    value: String,
    hint: &'static str,
    ontake: EventHandler<String>,
) -> Element {
    let mut typed = use_signal(|| None::<String>);
    let shown = typed().unwrap_or_else(|| value.clone());
    rsx! {
        div { style: "flex:1 1 0; min-width:0; display:flex; flex-direction:column; gap:4px; font-size:12px;",
            span { style: "display:flex; align-items:center; gap:5px; height:16px; color:{DIM};",
                "{label}"
                if let Some(note) = note {
                    {note.drawn(DIM)}
                }
            }
            input {
                "data-song": "{mark}",
                r#type: "text",
                inputmode: if note.is_some() { "decimal" } else { "text" },
                value: "{shown}",
                placeholder: "{hint}",
                style: "width:100%; height:{TOUCH}px; box-sizing:border-box; padding:0 10px; border-radius:8px; border:1px solid {RIM}; background:#1D1E22; color:{INK}; font-size:16px;",
                oninput: move |event| typed.set(Some(event.value())),
                onblur: move |_| {
                    if let Some(text) = typed.peek().clone() {
                        ontake.call(text);
                    }
                    typed.set(None);
                },
                // Its keys are its own; Enter writes the line.
                onkeydown: move |event| {
                    event.stop_propagation();
                    match event.key().to_string().as_str() {
                        "Enter" => {
                            if let Some(text) = typed.peek().clone() {
                                ontake.call(text);
                            }
                            typed.set(None);
                        }
                        "Escape" => typed.set(None),
                        _ => {}
                    }
                },
            }
        }
    }
}

/// The song's tempo, meter and key, typed (a phone's Inspector has them: the
/// control bar's display is dragged with a pointer), side by side.
#[component]
pub fn SongFields() -> Element {
    let keyflow: Keyflow = use_context();
    let page = keyflow.last_page.read().clone();
    let meter = if page.meter.0 == 0 || page.meter.1 == 0 {
        (4, 4)
    } else {
        page.meter
    };
    let note = NoteValue::counted_in(meter.0.into(), meter.1.into());
    let tempo = shown_bpm(page.tempo.unwrap_or(120.0), note);
    rsx! {
        div { style: "display:flex; gap:10px;",
        SongInput {
            mark: "tempo",
            label: "Tempo",
            note,
            value: format!("{tempo:.0}"),
            hint: "beats a minute",
            ontake: move |text: String| {
                // A phone's number keys have the comma where that is the decimal mark.
                if let Some(bpm) = typed_bpm(&text.replace(',', "."), note) {
                    keyflow.set_header(Some(bpm), None);
                }
            },
        }
        SongInput {
            mark: "meter",
            label: "Meter",
            value: format!("{}/{}", meter.0, meter.1),
            hint: "4/4",
            ontake: move |text: String| {
                if let Some(meter) = typed_meter(&text) {
                    keyflow.set_header(None, Some(meter));
                }
            },
        }
        SongInput {
            mark: "key",
            label: "Key",
            value: page.key.as_deref().map(shown).unwrap_or_default(),
            hint: "F#m",
            ontake: move |text: String| {
                if !text.trim().is_empty() {
                    keyflow.set_key(text.trim().to_owned());
                }
            },
        }
        }
    }
}
