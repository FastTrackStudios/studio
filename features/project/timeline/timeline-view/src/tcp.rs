//! The track control panel: each track's row and each envelope lane's row,
//! drawn by the look's pages (`tcp.row`;
//! `tcp.envelope`, `tcp.empty`).
//!
//! The view says what a row shows (its track, how deep it is, what is
//! being typed into its name) and does what its hit areas are pressed for;
//! the pack decides everything about how it looks and where each control
//! sits, down to which side of the row mute is on. A hit area the page
//! places (`@mute`) becomes a box with that name (`data-control="mute"`)
//! that takes the press.
//!
//! (Old Studio drew this row from a pack the same way: `skin::row_fields`
//! and `record_panel`, `6985ad98f`
//! `views/arrangement/view/src/arrangement.rs`. The rewrite's first port
//! drew REAPER's chrome in code, `strip-art`; that is gone from here.)

use ::theme::current::use_look;
use ::theme::look::{Color, Look};
use ::theme::pages::{Drawn, Values};
use mixer_view_model::Strip as Track;
use mixer_view_model::gesture as strip_gesture;
use mixer_view_model::input::input_text;

use mixer_store::{run, use_execute, use_live_track, use_meters, use_strips, use_track_store};

use crate::prelude::*;
use project::ProjectState;
use timeline::Timeline;
use timeline_lanes::painted::{self, picture, place};

/// How far a folder level indents a row's name, px.
const INDENT: f32 = 10.0;

/// The track panel's width: the pack's `tcp.row` as it drew it.
#[must_use]
pub fn panel_width(look: &Look) -> f32 {
    look.pages
        .theme_of("tcp.row")
        .and_then(|t| t.authored_size("tcp.row"))
        .map_or(343.0, |(w, _)| w as f32)
}

/// Below this width the compact rail, name, meter and switches stand alone.
pub const NARROW: f32 = 230.0;

/// Who the panel's rows are for: which page draws them, and says where each
/// of their controls is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowsFor {
    /// The desktop's rows (`tcp.row`).
    #[default]
    Mouse,
    /// A phone's: the controls with room for a finger (`tcp.row`).
    Fingers {
        /// Whether record arm is among them: in the recording mode.
        arm: bool,
    },
}

/// How big a finger's row writes a name, px.
const FINGER_NAME_SIZE: f64 = 15.0;

impl RowsFor {
    /// The page that draws a row.
    pub(crate) const fn page(self) -> &'static str {
        "tcp.row"
    }

    /// Whether a row has record arm.
    const fn has_arm(self) -> bool {
        match self {
            RowsFor::Mouse => true,
            RowsFor::Fingers { arm } => arm,
        }
    }

    /// How big a name's letters are.
    const fn name_size(self) -> f64 {
        match self {
            RowsFor::Mouse => NAME_SIZE,
            RowsFor::Fingers { .. } => FINGER_NAME_SIZE,
        }
    }

    /// The room a name's box `room` wide has for it, as wide as it would be
    /// for the desktop's letters ([`crate::cut_name`]'s).
    pub(crate) fn name_room(self, room: f64) -> f64 {
        room * NAME_SIZE / self.name_size()
    }

    /// A row's height as its page is drawn.
    pub(crate) fn height(self, look: &Look) -> f32 {
        if let Self::Fingers { arm } = self {
            return if arm { 88.0 } else { 72.0 };
        }
        let page = self.page();
        let drawn = look.pages.theme_of(page).and_then(|theme| theme.authored_size(page));
        drawn.map_or(70.0, |(_, h)| h as f32)
    }
}

/// How big the desktop's rows write a name, px.
const NAME_SIZE: f64 = 11.0;

/// How much narrower than its page a row is laid out in a panel `width` wide.
fn less(look: &Look, width: f32) -> f32 {
    let full = panel_width(look);
    if width < NARROW { 0.0 } else { (full - width).max(0.0) }
}

/// A row's height when nothing says otherwise: the pack's `tcp.row` as
/// drawn, less the line under it.
#[must_use]
pub fn row_height(look: &Look) -> f32 {
    RowsFor::Mouse.height(look)
}

/// What a row's controls are called in a page (`@name`) and to a script
/// (`data-control`): the same word.
const CONTROLS: &[&str] = &[
    "number",
    "name",
    "folder",
    "arm",
    "input",
    "monitor",
    "volume",
    "pan",
    "routing",
    "fx",
    "mute",
    "solo",
    "phase",
    "envelopes",
    "hits",
    "best-comp",
    "lanes",
];

use mixer_view_model::icon_kind;

/// Where a row's icon is: its place and size (px), and whether it's the
/// big one, centred under a tall row's second line.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct IconPlace {
    pub x: f32,
    pub y: f32,
    pub size: f32,
    pub big: bool,
}

/// Where a row's icon goes, or none in a row too short for one: a row
/// `height` tall, `indent` in, `panel_w` wide (Logic's, the owner,
/// 2026-12-15). Inline it scales with the row, down its left side past the
/// rail, the top line's controls after it; once the row has room under its
/// second line, it's large and centred there.
#[must_use]
pub fn icon_place(height: f32, indent: f32, panel_w: f32) -> Option<IconPlace> {
    placed_icon(height, indent, panel_w, BIG_ICON_MOST)
}

// Showing every take can make a folder taller than the window. Keep its
// symbol centred in the same space without magnifying it with each lane.
const FOLDER_ICON_MOST: f32 = 64.0;

fn placed_icon(height: f32, indent: f32, panel_w: f32, limit: f32) -> Option<IconPlace> {
    // The big icon's room: across the panel (past the rail, short of the
    // meter), under the second line's controls.
    let (left, right) = (indent + 22.0, panel_w - 56.0);
    let (top, bottom) = (BIG_ICON_TOP, height - 6.0);
    if bottom - top >= BIG_ICON_LEAST && right - left >= BIG_ICON_LEAST {
        let size = ((bottom - top).min(right - left) * 0.8).clamp(BIG_ICON_LEAST, limit);
        return Some(IconPlace {
            x: left + (right - left - size) / 2.0,
            y: top + (bottom - top - size) / 2.0,
            size,
            big: true,
        });
    }
    // Inline: as tall as the row lets it, centred down it.
    let size = (height - 12.0).min(INLINE_ICON_MOST);
    if size < INLINE_ICON_LEAST {
        return None;
    }
    Some(IconPlace {
        x: indent + 23.0,
        y: (height - size) / 2.0,
        size,
        big: false,
    })
}

/// Where the top line's controls start (record, then the name): after the
/// inline icon, else just past the rail.
#[must_use]
pub fn line_lead(icon: Option<IconPlace>, indent: f32) -> f32 {
    match icon {
        Some(icon) if !icon.big => icon.x + icon.size + 5.0,
        _ => indent + 24.0,
    }
}

/// The inline icon's least and most size, px.
const INLINE_ICON_LEAST: f32 = 8.0;
const INLINE_ICON_MOST: f32 = 30.0;
/// Where the big icon's room starts (under the row's second line), and its
/// least and most size, px.
const BIG_ICON_TOP: f32 = 58.0;
const BIG_ICON_LEAST: f32 = 56.0;
const BIG_ICON_MOST: f32 = 160.0;

/// What's behind a row's words: the panel's ground, tinted by the track's
/// own colour, if it has one.
fn row_tint(look: &Look, own: Option<Color>) -> Color {
    let ground = look.tcp.ground;
    own.map_or(ground, |_| ground.mix(look.track(own), look.tracks.tint))
}

/// How big `number` is, and where it starts: its box centred in the rail (an
/// em of Inter is about 0.6 of the size across a digit).
fn number_place(number: &str, indent: f32) -> (f32, f32) {
    let size = if number.len() < 3 { 11.0 } else { 9.0 };
    (size, indent + (20.0 - 0.6 * size * number.len() as f32) / 2.0)
}

/// `track`'s fields for its row's page (`tcp.row`): what the
/// spec lists for them.
pub(crate) fn row_values(look: &Look, track: &Track, at: RowAt<'_>) -> Values {
    let own = track.color.map(painted::rgb);
    let colour = look.track(own);
    // On touch the number and its rail share a 44 px target with the fold button.
    let levels = if at.width < NARROW {
        0
    } else if matches!(at.rows, RowsFor::Fingers { .. }) {
        2
    } else {
        3
    };
    let indent = at.depth.min(levels) as f32 * INDENT;
    // Its place among all the song's tracks, as its strip says it: the same
    // with a folder shut over it. The master has none.
    let number = match track.id {
        mixer::StripId::Track(_) => (track.index + 1).to_string(),
        mixer::StripId::Master(_) => String::new(),
    };
    let (number_size, number_x) = number_place(&number, indent);
    let name = match at.renaming {
        Some(typed) => format!("{typed}|"),
        None if track.vca_muted => format!("VCA M · {}", track.name),
        None if track.vca_control => format!("VCA · {}", track.name),
        None => track.name.clone(),
    };
    let name = if track.edit_locked && at.renaming.is_none() {
        format!("Locked · {name}")
    } else {
        name
    };
    let name = if at.renaming.is_none() && !track.groups.is_empty() {
        let slots = track.groups.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
        format!("G{slots} · {name}")
    } else {
        name
    };
    let values = Values::new()
        .text("track.name", &track.name)
        .num("track.number", f64::from(track.index + 1))
        .color("track.color", colour)
        .flag("track.has_color", own.is_some())
        .flag("track.selected", at.selected)
        .flag("track.folder", track.is_folder)
        .flag("track.collapsed", at.collapsed)
        .num("track.depth", f64::from(at.depth))
        .color("track.tint", row_tint(look, own))
        .color("track.band", own.map_or(look.tcp.rail, |_| colour))
        .flag("track.parent_send", track.parent_send)
        .flag("track.mute", track.muted)
        .flag("track.vca_control", track.vca_control)
        .flag("track.vca_muted", track.vca_muted)
        .flag("track.volume_locked", track.volume_locked)
        .flag("track.solo", track.soloed)
        .flag("track.armed", track.armed)
        .num(
            "track.monitor",
            match track.input_monitor {
                mixer::Monitoring::Off => 0.0,
                mixer::Monitoring::On => 1.0,
                _ => 2.0,
            },
        )
        .flag("track.phase", track.phase_inverted)
        .num("track.fader", mixer_view_model::fader::fader_position(track.volume))
        .num("track.volume", track.volume)
        .text("track.volume_label", &mixer_view_model::db_label(track.volume))
        .num("track.pan", track.pan.clamp(-1.0, 1.0))
        .num("track.fx", f64::from(track.fx_count))
        .num("track.lanes", f64::from(track.lane_count))
        .flag("track.hits", track.finds_hits)
        .flag("track.takes", track.has_takes)
        .num("track.sends", f64::from(track.send_count))
        .num("track.receives", f64::from(track.receive_count))
        .num("row.indent", f64::from(indent))
        .text("row.number", &number)
        .num("row.number_size", number_size.into())
        .num("row.number_x", number_x.into())
        .num("row.icon_kind", icon_kind(track).number())
        .text("row.name", &name)
        .num("row.name_size", at.rows.name_size())
        .text("row.input", &input_text(track))
        .flag("row.renaming", at.renaming.is_some())
        .flag("ui.fingers", matches!(at.rows, RowsFor::Fingers { .. }))
        .flag("ui.recording", at.rows.has_arm())
        .text(
            "track.automation",
            mixer_view_model::modes::mode_label(track.automation_mode).unwrap_or("Trim"),
        )
        .flag("ui.automation", true)
        .text("ui.hover", at.hover.unwrap_or(""))
        .text("ui.pressed", "");
    let values = values.num("row.less", f64::from(less(look, at.width)));
    ByHeight::of(look, track, indent, at.width).put(values, at.height)
}

/// The lowest folder's row with room for its number under the mark that
/// folds it (which ends 14 px down), and where the number stands then.
const FOLDER_NUMBER_FROM: f32 = 24.0;
const FOLDER_NUMBER_AT: f32 = 23.0;

/// What a row's number, icon and name's start stand by besides its height:
/// the rows' zoom changes that with nothing else of the track.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ByHeight {
    folder: bool,
    /// Whether it has more take lanes than one.
    lanes: bool,
    indent: f32,
    panel: f32,
    /// No room for an icon beside the name.
    narrow: bool,
}

impl ByHeight {
    fn of(look: &Look, track: &Track, indent: f32, width: f32) -> ByHeight {
        let less = less(look, width);
        ByHeight {
            folder: track.is_folder,
            lanes: track.lane_count > 1,
            indent,
            panel: panel_width(look) - less,
            narrow: less > 20.0,
        }
    }

    /// Those of `track`'s row, `depth` folders in.
    pub(crate) fn of_row(look: &Look, track: &Track, depth: u32, width: f32) -> ByHeight {
        ByHeight::of(look, track, depth.min(3) as f32 * INDENT, width)
    }

    /// `values` with them where a row `height` tall has them.
    pub(crate) fn put(self, values: Values, height: f32) -> Values {
        let icon = self.icon(height);
        let (x, y, size) = icon.map_or((0.0, 0.0, 0.0), |icon| (icon.x, icon.y, icon.size));
        values
            .num("row.number_baseline", f64::from(self.number_baseline(height)))
            .flag("row.has_number", !self.folder || height >= FOLDER_NUMBER_FROM)
            .flag("row.icon", icon.is_some())
            .num("row.icon_x", f64::from(x))
            .num("row.icon_y", f64::from(y))
            .num("row.icon_size", f64::from(size))
            .num("row.lead", f64::from(line_lead(icon, self.indent)))
    }

    /// Its number's, in the rail's middle, and on a low folder's row under
    /// the mark that folds it.
    fn number_baseline(self, height: f32) -> f32 {
        let middle = height / 2.0 + 4.0;
        if self.folder {
            middle.max((height - 2.0).min(FOLDER_NUMBER_AT))
        } else {
            middle
        }
    }

    fn icon(self, height: f32) -> Option<IconPlace> {
        // A take stack adds waveform rows, not space for the track artwork.
        let height = if self.lanes { height.min(70.) } else { height };
        let most = if self.folder { FOLDER_ICON_MOST } else { BIG_ICON_MOST };
        placed_icon(height, self.indent, self.panel, most).filter(|icon| icon.big || !self.narrow)
    }
}

/// Where a row's hit areas are (`@number`, `@mute`…), as the page that draws
/// it puts them: what the arrangement publishes for its tools.
pub(crate) fn row_targets(
    look: &Look,
    rows: RowsFor,
    track: &Track,
    (width, height): (f32, f32),
    depth: u32,
    selected: bool,
    collapsed: bool,
) -> Vec<(String, kurbo::Rect)> {
    let at = RowAt {
        rows,
        width,
        height,
        depth,
        selected,
        collapsed,
        renaming: None,
        hover: None,
    };
    look.pages
        .places(rows.page(), (f64::from(width), f64::from(height)), &row_values(look, track, at))
        .targets
}

/// Where a row is and what it shows beyond its track.
#[derive(Clone, Copy)]
pub(crate) struct RowAt<'a> {
    pub(crate) rows: RowsFor,
    /// The panel's width.
    pub(crate) width: f32,
    pub(crate) height: f32,
    pub(crate) depth: u32,
    pub(crate) selected: bool,
    pub(crate) collapsed: bool,
    pub(crate) renaming: Option<&'a str>,
    pub(crate) hover: Option<&'static str>,
}

/// An armed row's input list, open under its input field: the
/// `input-select` crate's menu (REAPER's: no input, mono, stereo, MIDI by
/// device and channel with the virtual keyboard, monitoring), the window's
/// `input_select::Sources` saying what there is and running each choice's
/// action. Nothing for the master, which records nothing. `left` and `top`
/// are the window's where its size (`window`) is given, and the menu is over
/// the whole of it; else the box's it's drawn in.
#[component]
pub(crate) fn InputList(
    track: Track,
    left: f32,
    top: f32,
    width: f32,
    #[props(default)] window: Option<(f64, f64)>,
    onchosen: EventHandler<()>,
) -> Element {
    let mixer::StripId::Track(id) = track.id else {
        return rsx! {};
    };
    let layer = if window.is_some() {
        "position:fixed; inset:0; z-index:200;"
    } else {
        "display:contents;"
    };
    rsx! {
        div { "data-input-list": "", style: layer,
            input_select::InputMenu {
                track: id,
                input: track.record_input,
                port: track.input_port.clone(),
                monitoring: track.input_monitor,
                left,
                top,
                width: width.max(220.0),
                room: window,
                onchosen,
            }
        }
    }
}

/// One track's row in the panel, drawn by the pack's `tcp.row`.
///
/// Public so a test, a playground or a design review can photograph a row
/// without a backend behind it.
#[component]
pub fn TrackRow(
    track: Track,
    /// The row's height (the line under it is one more).
    #[props(default = 70.0)]
    height: f32,
    /// How deep in folders the track is (0 = top level).
    #[props(default)]
    depth: u32,
    #[props(default)] selected: bool,
    #[props(default)] collapsed: bool,
    #[props(default)] onfoldertoggle: Option<EventHandler<()>>,
    /// The name as it's being typed, when it is (a double-click on the name
    /// starts it): drawn in place of the name, with a caret.
    #[props(default)]
    renaming: Option<String>,
    /// A double-click on the name: start typing a new one.
    #[props(default)]
    onrename: Option<EventHandler<()>>,
    /// A knob pressed, at that height in the window: the arrangement
    /// follows the drag and sends one edit when it's let go.
    #[props(default)]
    onknob: Option<EventHandler<(timeline_view_model::gesture::Knob, f32)>>,
    /// A click on the panel: select the track (true: add to the selection).
    #[props(default)]
    onselect: Option<EventHandler<bool>>,
    /// A drum folder's hits found; the takes of a row with more than one
    /// comped as proposed.
    #[props(default)]
    onhits: Option<EventHandler<()>>,
    #[props(default)] onbestcomp: Option<EventHandler<()>>,
    /// The envelope button: the track's volume and pan lanes shown.
    #[props(default)]
    onenvelopes: Option<EventHandler<()>>,
    /// Painted by the arrangement's canvas: this is only the row's named
    /// boxes (its controls, its meter), with no picture of its own.
    #[props(default)]
    painted: bool,
) -> Element {
    // The store first, the prop as the seed — see `use_live_track`.
    let live = use_live_track(&track);
    let live = live.read();
    let track = live.as_ref().unwrap_or(&track).clone();
    let look = use_look();
    let execute = use_execute();
    let mut hover = use_signal(|| None::<&'static str>);
    let mut choosing_input = use_signal(|| false);
    let width = panel_width(&look);
    let at = RowAt {
        rows: RowsFor::Mouse,
        width,
        height,
        depth,
        selected,
        collapsed,
        renaming: renaming.as_deref(),
        hover: hover(),
    };
    let values = row_values(&look, &track, at);
    let drawn = painted::draw(&look, "tcp.row", (width, height), &values, &format!("tcp{}", track.guid));
    let meter = drawn.slot("meter").map(|(at, ink)| (at, ink.to_owned()));
    // The input list hangs under the input field, while the field is there.
    let input_field = drawn.target("input").filter(|_| choosing_input());

    rsx! {
        div {
            class: "relative shrink-0",
            "data-testid": "tcp-{track.guid}",
            "data-tcp-track": "{track.guid}",
            "data-edit-locked": "{track.edit_locked}",
            "data-track-name": "{track.name}",
            "data-selected": "{selected}",
            onclick: move |evt: MouseEvent| {
                if let Some(onselect) = onselect {
                    let held = evt.modifiers();
                    onselect.call(held.ctrl() || held.meta());
                }
            },
            style: "position:relative; width:{width}px; height:{height + 1.0}px;",
            if !painted {
                {picture(&drawn, 0.0, 0.0)}
            }
            if let (Some((at, ink)), false) = (meter, painted) {
                RowMeter { guid: track.guid.clone(), left: at.x0 as f32, top: at.y0 as f32, width: at.width() as f32, height: at.height() as f32, ink }
            }
            for name in CONTROLS.iter().copied().filter(|name| drawn.target(name).is_some()) {
                {
                    let style = place(&drawn, name).unwrap_or_default();
                    let track = track.clone();
                    rsx! {
                        div {
                            key: "{name}",
                            "data-control": "{name}",
                            "data-renaming": if name == "name" { "{renaming.is_some()}" },
                            // The input in full, for the pointer over a field
                            // too narrow for it.
                            title: if name == "input" { "{input_text(&track)}" },
                            style: "{style} cursor:{cursor(name)};",
                            onmouseenter: move |_| hover.set(Some(name)),
                            onmouseleave: move |_| hover.set(None),
                            onmousedown: move |evt: MouseEvent| {
                                let y = evt.client_coordinates().y as f32;
                                match name {
                                    // Its press is the reorder tool's (#1138), through
                                    // the arrangement's handlers.
                                    "number" => {}
                                    "volume" | "pan" => {
                                        let knob = if name == "volume" { timeline_view_model::gesture::Knob::Volume } else { timeline_view_model::gesture::Knob::Pan };
                                        if let Some(onknob) = onknob {
                                            onknob.call((knob, y));
                                        }
                                    }
                                    "mute" => run(execute, "mute", strip_gesture::toggle_mute(&track)),
                                    "solo" => run(execute, "solo", strip_gesture::toggle_solo(&track)),
                                    "arm" => run(execute, "arm", strip_gesture::toggle_arm(&track)),
                                    "monitor" => run(execute, "monitor", strip_gesture::step_monitoring(&track)),
                                    "phase" => run(execute, "phase", strip_gesture::toggle_phase(&track)),
                                    "routing" => run(execute, "routing", strip_gesture::toggle_parent_send(&track)),
                                    _ => {}
                                }
                            },
                            onclick: move |evt: MouseEvent| {
                                if name == "input" {
                                    evt.stop_propagation();
                                    choosing_input.toggle();
                                    return;
                                }
                                let handler = match name {
                                    "folder" => onfoldertoggle,
                                    "envelopes" => onenvelopes,
                                    "hits" => onhits,
                                    "best-comp" => onbestcomp,
                                    _ => None,
                                };
                                if let Some(handler) = handler {
                                    evt.stop_propagation();
                                    handler.call(());
                                }
                            },
                            ondoubleclick: move |evt: MouseEvent| {
                                if name == "name" {
                                    evt.stop_propagation();
                                    if let Some(onrename) = onrename {
                                        onrename.call(());
                                    }
                                }
                            },
                        }
                    }
                }
            }
            if let Some(field) = input_field {
                InputList {
                    track: track.clone(),
                    left: field.x0 as f32,
                    top: field.y1 as f32,
                    width: field.width() as f32,
                    onchosen: move |()| choosing_input.set(false),
                }
            }
        }
    }
}

/// The pointer over a control.
fn cursor(name: &str) -> &'static str {
    match name {
        "number" => "grab",
        "volume" | "pan" => "ns-resize",
        "name" => "text",
        _ => "pointer",
    }
}

/// A row's meter, in its slot: the track's levels, left over right, in the
/// slot's ink. Its own leaf, so the levels (many times a second) redraw
/// this and not the row.
#[component]
fn RowMeter(guid: String, left: f32, top: f32, width: f32, height: f32, ink: String) -> Element {
    let meters = use_meters();
    let signal = use_memo(use_reactive!(|guid| meters.signal(&guid)));
    let levels = signal()();
    // Amplitude to dB, then the meters' scale (`level-scale`, the mixer's).
    let bar = |level: f32| {
        let db = 20.0 * f64::from(level.max(1e-6)).log10();
        (level_scale::meter_norm(db) as f32).clamp(0.0, 1.0) * height
    };
    let (l, r) = (bar(levels.peak_left), bar(levels.peak_right));
    let half = (width / 2.0).max(1.0);
    rsx! {
        div {
            "data-meter": "{guid}",
            style: "position:absolute; left:{left}px; top:{top}px; width:{width}px; height:{height}px; pointer-events:none; color:{ink};",
            div { style: "position:absolute; left:0; bottom:0; width:{half - 0.5}px; height:{l}px; background:currentColor;" }
            div { style: "position:absolute; left:{half}px; bottom:0; width:{half - 0.5}px; height:{r}px; background:currentColor;" }
        }
    }
}

/// An envelope lane's row in the panel, drawn by the pack's `tcp.envelope`.
#[component]
pub fn EnvcpRow(
    name: String,
    /// The lane's height — the same number the arrange lane draws at,
    /// through `plan_rows`.
    height: f32,
    #[props(default)] armed: bool,
    #[props(default)] bypassed: bool,
    /// An FX-parameter envelope (its own plates, in a pack that draws them).
    #[props(default)]
    fx_param: bool,
    /// Fader position 0..1.
    #[props(default = 0.7)]
    value: f32,
    /// The readout's text.
    #[props(default)]
    readout: String,
    /// The envelope's colour, as the lanes draw it.
    #[props(default)]
    tint: Option<Color>,
    /// Painted by the arrangement's canvas: this is only the row's box.
    #[props(default)]
    painted: bool,
) -> Element {
    let look = use_look();
    let width = panel_width(&look);
    let values = Values::new()
        .text("lane.name", &name)
        .flag("envelope.armed", armed)
        .flag("envelope.bypassed", bypassed)
        .flag("envelope.fx_param", fx_param)
        .num("envelope.value", f64::from(value))
        .text("envelope.readout", &readout)
        .color("lane.tint", tint.unwrap_or(look.lanes.other));
    let drawn = painted::draw(&look, "tcp.envelope", (width, height + 1.0), &values, &format!("envcp-{name}"));
    rsx! {
        div {
            "data-envcp": "{name}",
            style: "position:relative; width:{width}px; height:{height + 1.0}px; overflow:hidden;",
            if !painted {
                {picture(&drawn, 0.0, 0.0)}
            }
        }
    }
}

/// The panel under the last track: a double-click adds one.
#[component]
pub fn EmptyPanel(
    height: f32,
    onadd: EventHandler<()>,
    /// Painted by the arrangement's canvas: this is only the panel's boxes.
    #[props(default)]
    painted: bool,
) -> Element {
    let look = use_look();
    let width = panel_width(&look);
    let drawn = painted::draw(&look, "tcp.empty", (width, height), &Values::new(), "tcp-empty");
    let add = place(&drawn, "add").unwrap_or_default();
    rsx! {
        div {
            "data-tcp-empty": "",
            style: "position:relative; width:{width}px; height:{height}px;",
            if !painted {
                {picture(&drawn, 0.0, 0.0)}
            }
            div { "data-control": "add", style: "{add}", ondoubleclick: move |_| onadd.call(()) }
        }
    }
}

/// The track control panel as a **standalone surface** — the dock panel,
/// a window pane, a test harness: a column of [`TrackRow`]s with the track
/// store, the feed that keeps it current, and the edits they make.
#[component]
pub fn TrackPanel(
    /// The project, as it is now.
    project: ProjectState,
    /// This person's presence and this window's view (selection, folds),
    /// when the panel sits with an arrangement. Without one the panel
    /// keeps its own folds.
    #[props(default)]
    timeline: Option<Timeline>,
    /// Where every edit goes.
    execute: Callback<mixer_view_model::Edit, Result<(), mixer_view_model::Refusal>>,
) -> Element {
    let store = use_track_store();
    let execute = use_context_provider(|| mixer_store::Execute(execute));
    let mut strips = mixer_view_model::strips(&project, timeline.as_ref());
    mixer_store::use_missing_ports(&mut strips);
    use_strips(store, strips.clone());
    let mut folders = mixer_store::use_folder_state();
    let look = use_look();
    let width = panel_width(&look);
    let height = row_height(&look);

    // Project order, from the view model's rows. Shut folders: the
    // timeline's when there is one, the panel's own when not.
    let folded = timeline
        .as_ref()
        .map_or_else(|| folders.read().clone(), |timeline| timeline.view.folded.clone());
    let (visible, depths) = mixer_view_model::visible(&strips, &folded);

    rsx! {
        div {
            class: "daw-tcp",
            "data-testid": "tcp-panel",
            "data-tcp": "",
            style: "height:100%; width:{width}px; overflow-y:auto; overflow-x:hidden;",
            for (i, track) in visible.iter().enumerate() {
                {
                    let guid = track.guid.clone();
                    let collapsed = matches!(track.id, mixer::StripId::Track(id) if folded.contains(&id));
                    let (strip, timeline) = (track.clone(), timeline.clone());
                    rsx! {
                        TrackRow {
                            key: "{guid}",
                            track: track.clone(),
                            height: track.height.map_or(height, |own| own as f32),
                            depth: depths.get(i).copied().unwrap_or(0),
                            selected: track.selected,
                            collapsed,
                            onfoldertoggle: move |()| match (&timeline, strip.id) {
                                // Shared with the arrangement: the timeline's fold.
                                (Some(timeline), _) => run(
                                    execute,
                                    "fold",
                                    mixer_view_model::fold(&strip, timeline).map(mixer_view_model::Edit::from),
                                ),
                                (None, mixer::StripId::Track(id)) => {
                                    let mut folds = folders.write();
                                    match folds.iter().position(|folder| *folder == id) {
                                        Some(at) => {
                                            folds.remove(at);
                                        }
                                        None => folds.push(id),
                                    }
                                }
                                (None, mixer::StripId::Master(_)) => {}
                            },
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use mixer_view_model::{IconKind, icon_said};

    use super::*;

    #[test]
    fn a_track_icon_is_its_folder_or_what_its_name_says() {
        assert_eq!(icon_said(true, "", "Drums", false), IconKind::Folder);
        assert_eq!(icon_said(false, "", "Lead Vox", false), IconKind::Vocals);
        assert_eq!(icon_said(false, "", "Snare Top", false), IconKind::Drums);
        assert_eq!(icon_said(false, "", "Bass DI", false), IconKind::Guitar);
        assert_eq!(icon_said(false, "", "Track 3", true), IconKind::Instrument, "recording MIDI");
        assert_eq!(
            icon_said(false, "piano.png", "Track 3", false),
            IconKind::Instrument,
            "its own icon's name"
        );
        assert_eq!(icon_said(false, "", "Room", false), IconKind::Audio);
    }

    #[test]
    fn white_words_read_on_the_lightest_and_the_darkest_tracks_row() {
        let look = Look::fts();
        for own in [0xffffff, 0xfacc15, 0x22d3ee, 0x0b0b0d] {
            let behind = row_tint(&look, Some(painted::rgb(own))).luminance();
            let contrast = 1.05 / (behind + 0.05);
            assert!(contrast > 7.0, "{own:06x}: {contrast}");
        }
    }

    #[test]
    fn a_tall_folder_keeps_a_small_centred_icon() {
        let folder = placed_icon(900., 18., 343., FOLDER_ICON_MOST).unwrap();
        let ordinary = icon_place(900., 18., 343.).unwrap();
        assert_eq!(folder.size, 64.);
        assert_eq!(ordinary.size, 160.);
        assert_eq!(folder.x + folder.size / 2., ordinary.x + ordinary.size / 2.);
        assert_eq!(folder.y + folder.size / 2., ordinary.y + ordinary.size / 2.);
        assert_eq!(placed_icon(42., 18., 343., FOLDER_ICON_MOST), icon_place(42., 18., 343.));
    }

    #[test]
    fn a_short_row_has_its_icon_inline_and_a_tall_one_large_and_centred() {
        assert_eq!(icon_place(6.0, 0.0, 343.0), None, "too short for one");
        let small = icon_place(24.0, 0.0, 343.0).expect("inline");
        assert!(!small.big && small.size < 20.0 && small.x > 20.0, "small, past the rail: {small:?}");
        let middling = icon_place(70.0, 0.0, 343.0).expect("a 70 px row: inline");
        assert!(
            !middling.big && (middling.size - INLINE_ICON_MOST).abs() < 0.01,
            "as big as an inline one gets: {middling:?}"
        );
        assert!((middling.y + middling.size / 2.0 - 35.0).abs() < 0.01, "centred down the row");
        assert!(
            line_lead(Some(middling), 0.0) > middling.x + middling.size,
            "the top line starts after it"
        );
        let big = icon_place(300.0, 0.0, 343.0).expect("big");
        assert!(big.big && big.size > 100.0, "large: {big:?}");
        assert!(big.y >= BIG_ICON_TOP && big.y + big.size <= 294.0, "under the second line");
        assert!(
            (big.x + big.size / 2.0 - (22.0 + (343.0 - 56.0 - 22.0) / 2.0)).abs() < 0.5,
            "centred across"
        );
        assert_eq!(line_lead(Some(big), 0.0), 24.0, "big: the top line just past the rail");
        assert!(
            icon_place(2000.0, 0.0, 343.0).expect("huge").size <= BIG_ICON_MOST,
            "never bigger than the most"
        );
    }

    /// Rows of every shape: short, inline-icon and big-icon heights with the
    /// edges between them, twenty folder levels, and a plain, an armed and a
    /// folder track.
    fn every_row(mut each: impl FnMut(&Track, RowAt<'_>)) {
        let plain = Track::new(track::TrackId(1), 0, "Kick");
        let mut armed = plain.clone();
        armed.armed = true;
        let mut folder = plain.clone();
        folder.is_folder = true;
        for track in [&plain, &armed, &folder] {
            for height in [
                12.0, 24.0, 38.0, 40.0, 57.0, 58.0, 64.0, 70.0, 93.0, 94.0, 119.0, 120.0, 121.0, 160.0, 300.0,
            ] {
                for depth in 0..=20 {
                    each(
                        track,
                        RowAt {
                            rows: RowsFor::Mouse,
                            width: 343.0,
                            height,
                            depth,
                            selected: false,
                            collapsed: false,
                            renaming: None,
                            hover: None,
                        },
                    );
                }
            }
        }
    }

    /// The rows' zoom draws a row taller than it was laid out: its icon, its
    /// number and its name's start go where a row that tall has them.
    #[test]
    fn a_zoomed_row_is_a_row_of_that_height() {
        let look = Look::fts();
        every_row(|track, at| {
            let laid_out = RowAt { height: 47.0, ..at };
            let zoomed = ByHeight::of_row(&look, track, at.depth, at.width).put(row_values(&look, track, laid_out), at.height);
            assert_eq!(
                zoomed.key(),
                row_values(&look, track, at).key(),
                "{} px, {} deep",
                at.height,
                at.depth
            );
        });
    }

    #[test]
    fn a_name_fits_the_phone_and_full_panel_without_covering_the_knobs() {
        let look = Look::fts();
        every_row(|track, at| {
            for width in [150., 180., 343.] {
                let places = look
                    .pages
                    .places("tcp.row", (width, at.height.into()), &row_values(&look, track, at));
                let name = places.target("name").unwrap();
                assert!(
                    name.width() >= 30. && name.x1 <= width,
                    "{at_height} {width} {name:?}",
                    at_height = at.height
                );
                // From 38 px a row has a line for its name alone, and every
                // control still under it inside the row.
                if width < 230. {
                    assert!(places.target("volume").is_none());
                } else if at.height >= 38. {
                    let volume = places.target("volume").unwrap();
                    assert!(name.y1 <= volume.y0 && volume.y1 <= f64::from(at.height));
                }
            }
        });
    }

    /// A laptop's panel: every row keeps its name, its switches and its
    /// effects whole, none over another; from 38 px its knobs too.
    #[test]
    fn a_narrow_panels_rows_have_their_controls_inside_and_apart() {
        let look = Look::fts();
        let width = f64::from(NARROW);
        every_row(|track, at| {
            let at = RowAt { width: NARROW, ..at };
            let places = look
                .pages
                .places("tcp.row", (width, at.height.into()), &row_values(&look, track, at));
            let said = format!(
                "{} px, level {}, armed {}, folder {}",
                at.height, at.depth, track.armed, track.is_folder
            );
            let name = places.target("name").expect("a name");
            assert!(name.width() >= 48.0, "its name is read: {name:?}, {said}");
            let shown = |control: &str| places.target(control).is_some();
            assert!(shown("mute") && shown("solo"), "{said}");
            assert_eq!(shown("fx"), at.height >= 22.0, "{said}");
            assert_eq!((shown("volume"), shown("pan")), (at.height >= 38.0, at.height >= 38.0), "{said}");
            for (n, (one, a)) in places.targets.iter().enumerate() {
                assert!(a.x0 >= 0.0 && a.x1 <= width, "@{one} {a:?} is in the panel, {said}");
                for (other, b) in &places.targets[n + 1..] {
                    let shared = a.intersect(*b);
                    // (The knobs' and the switches' boxes meet by a pixel; a
                    // tall folder's picture begins at the foot of the tools
                    // over it, whose boxes reach 4 px lower to be pressed.)
                    let picture = one == "folder-art" || other == "folder-art";
                    let most = if picture { 4.0 } else { 1.0 };
                    assert!(
                        shared.width() <= 1.0 || shared.height() <= most,
                        "@{one} {a:?} over @{other} {b:?}, {said}"
                    );
                }
            }
        });
    }

    /// A phone's rows: every button is inside the row, over no other and as
    /// big as a finger; the name keeps room to be read.
    #[test]
    fn a_fingers_rows_have_their_controls_inside_and_apart() {
        const FINGER: f64 = 44.0;
        let look = Look::fts();
        let height = RowsFor::Fingers { arm: false }.height(&look);
        assert_eq!(height, 72.0);
        let plain = Track::new(track::TrackId(1), 0, "Kick");
        let mut folder = plain.clone();
        folder.is_folder = true;
        for (width, track, arm, depth) in [402.0, 375.0, 350.0, 343.0, 321.6, 320.0, 180.0]
            .into_iter()
            .flat_map(|width| [&plain, &folder].map(|track| (width, track)))
            .flat_map(|(width, track)| [false, true].map(|arm| (width, track, arm)))
            .flat_map(|(width, track, arm)| (0..=4).map(move |depth| (width, track, arm, depth)))
        {
            let said = format!("{width} px, level {depth}, record {arm}, folder {}", track.is_folder);
            let height = RowsFor::Fingers { arm }.height(&look);
            let targets = row_targets(&look, RowsFor::Fingers { arm }, track, (width, height), depth, false, false);
            let of = |name: &str| targets.iter().find(|(each, _)| each == name).map(|(_, at)| *at);
            for (name, there) in [
                ("folder", track.is_folder),
                ("arm", arm && width >= 310.),
                ("volume", width >= 310.),
                ("pan", width >= 310.),
                ("name", true),
                ("fx", width >= 310. && (arm || width >= 350.)),
                ("mute", true),
                ("solo", true),
            ] {
                let button = of(name);
                assert_eq!(button.is_some(), there, "@{name}, {said}");
                let small = button.is_some_and(|at| at.width() < FINGER || at.height() < FINGER);
                assert!(!small, "@{name} {button:?} is as big as a finger, {said}");
            }
            for (n, (one, a)) in targets.iter().enumerate() {
                assert!(
                    a.x0 >= 0.0 && a.y0 >= 0.0 && a.x1 <= f64::from(width) && a.y1 <= f64::from(height),
                    "@{one} {a:?} is in the row, {said}"
                );
                for (other, b) in &targets[n + 1..] {
                    assert!(a.intersect(*b).is_zero_area(), "@{one} {a:?} over @{other} {b:?}, {said}");
                }
            }
        }
    }

    #[test]
    fn a_partly_open_finger_panel_shows_the_whole_track_name() {
        let look = Look::fts();
        let rows = RowsFor::Fingers { arm: false };
        for (rows, width) in [(RowsFor::Mouse, 180.), (rows, 180.), (rows, 320.), (rows, 321.6), (rows, 343.)] {
            for (name, depth) in [("Vocals", 0), ("Harmony", 1), ("Harmony", 3), ("Percussion", 2)] {
                let track = Track::new(track::TrackId(1), 0, name);
                let at = RowAt {
                    rows,
                    width,
                    height: rows.height(&look),
                    depth,
                    selected: false,
                    collapsed: false,
                    renaming: None,
                    hover: None,
                };
                let values = row_values(&look, &track, at);
                let places = look.pages.places(rows.page(), (width.into(), at.height.into()), &values);
                let icon = places.slots.iter().any(|(name, _, _)| name == "icon");
                assert!(places.slots.iter().any(|(name, _, _)| name == "meter"));
                assert_eq!(icon, width >= 310. && depth == 0, "a nested number needs the icon's space");
                if width == 180. {
                    for control in ["mute", "solo", "name", "number"] {
                        let target = places.target(control).unwrap();
                        assert!(target.width() >= 44. && target.height() >= 44., "{control} {target:?}");
                    }
                    for hidden in ["volume", "pan", "fx", "arm"] {
                        assert!(places.target(hidden).is_none(), "{hidden}");
                    }
                }
                let picture = look
                    .pages
                    .draw(
                        rows.page(),
                        (width.into(), at.height.into()),
                        &values,
                        "test",
                        Color::rgb(255, 255, 255),
                        &mut |_, _| {},
                    )
                    .unwrap();
                assert!(picture.svg.contains(&format!(">{name}</text>")), "{width}: {name}");
            }
        }
    }

    #[test]
    fn finger_and_mouse_rows_light_the_same_switches_and_fold_the_folder() {
        let look = Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Drums");
        track.is_folder = true;
        for rows in [RowsFor::Mouse, RowsFor::Fingers { arm: true }] {
            let height = rows.height(&look);
            let draw = |track: &Track, collapsed| {
                let at = RowAt {
                    rows,
                    width: 402.,
                    height,
                    depth: 0,
                    selected: false,
                    collapsed,
                    renaming: None,
                    hover: None,
                };
                look.pages
                    .draw(
                        rows.page(),
                        (402., height.into()),
                        &row_values(&look, track, at),
                        "test",
                        Color::rgb(255, 255, 255),
                        &mut |_, _| {},
                    )
                    .unwrap()
                    .svg
            };
            assert_ne!(draw(&track, false), draw(&track, true));
            track.muted = true;
            track.soloed = true;
            let lit = draw(&track, false);
            assert!(lit.contains("rgb(255,95,87)") && lit.contains("rgb(255,210,63)"));
            track.muted = false;
            track.soloed = false;
            track.armed = true;
            assert!(draw(&track, false).contains("rgb(239,68,68)"));
            track.armed = false;
        }
    }

    #[test]
    fn the_desktops_rows_and_finger_rows_use_tcp_row() {
        let desktops = RowsFor::default();
        assert_eq!(desktops.page(), RowsFor::Fingers { arm: false }.page());
        assert_eq!((desktops.page(), desktops.has_arm()), ("tcp.row", true));
        assert_eq!(desktops.name_room(131.0), 131.0, "its names are cut as they were");
    }

    /// A folder's number is under the mark that folds it, never through it:
    /// a whole song is seen in rows about 29 px high.
    #[test]
    fn a_low_folders_number_is_clear_of_its_mark() {
        let row = |folder| ByHeight {
            folder,
            lanes: false,
            indent: 0.0,
            panel: 343.0,
            narrow: false,
        };
        // The mark's foot, and how far the number's digits rise.
        let (foot, digits) = (|height: f32| 3.0 + 11.0 * (height / 24.0).min(1.0), 8.0);
        for height in [24.0, 29.0, 36.0, 48.0, 90.0] {
            let baseline = row(true).number_baseline(height);
            assert!(baseline - digits >= foot(height) - 0.01, "{height}: {baseline}");
            assert!(baseline <= height - 2.0, "{height}: {baseline}");
        }
        assert_eq!(row(true).number_baseline(90.0), 49.0, "in the middle where there's room");
        assert_eq!(row(false).number_baseline(29.0), 18.5, "a track's is always");
    }

    /// The automation button was drawn over the inline icon (#1672).
    #[test]
    fn the_automation_button_is_clear_of_the_icon_and_every_other_control() {
        let look = Look::fts();
        let width = f64::from(panel_width(&look));
        every_row(|track, at| {
            for with_icon in [true, false] {
                let mut values = row_values(&look, track, at);
                if !with_icon {
                    values = values.flag("row.icon", false);
                }
                let places = look.pages.places("tcp.row", (width, f64::from(at.height)), &values);
                let said = format!(
                    "{} px, level {}, armed {}, folder {}",
                    at.height, at.depth, track.armed, track.is_folder
                );
                let button = places.target("envelopes");
                assert_eq!(button.is_some(), at.height >= 58.0, "shown when there's a second line: {said}");
                let Some(button) = button else { continue };
                assert!(
                    button.x0 >= 0.0 && button.y0 >= 0.0 && button.x1 <= width && button.y1 <= f64::from(at.height),
                    "inside the row: {button:?}, {said}"
                );
                let icon = places.slots.iter().find(|(name, _, _)| name == "icon").map(|(_, icon, _)| *icon);
                assert_eq!(icon.is_some(), with_icon, "the icon: {said}");
                let others = places
                    .targets
                    .iter()
                    .filter(|(name, _)| name != "envelopes")
                    .map(|(name, other)| (name.as_str(), *other));
                for (name, other) in others.chain(icon.map(|icon| ("the icon", icon))) {
                    let shared = button.intersect(other);
                    assert!(
                        shared.width() <= 0.0 || shared.height() <= 0.0,
                        "over {name}: {button:?} and {other:?}, {said}"
                    );
                }
                assert_eq!(places.hit(button.center()), Some("envelopes"), "a press on it is its own: {said}");
            }
        });
    }

    #[test]
    fn an_armed_rows_input_gives_way_to_the_automation_button() {
        let look = Look::fts();
        let mut track = Track::new(track::TrackId(1), 0, "Kick");
        track.armed = true;
        let targets = row_targets(&look, RowsFor::Mouse, &track, (343.0, 70.0), 0, false, false);
        let input = targets.into_iter().find(|(name, _)| name == "input").map(|(_, at)| at);
        let input = input.expect("an armed row's input");
        assert_eq!((input.x0, input.x1), (91.0, 246.0), "short of the button");
    }

    #[test]
    fn every_control_the_view_listens_on_is_a_hit_area_the_spec_lists_for_the_row() {
        let part = ::theme::spec::part("tcp.row").expect("the spec's row");
        for name in CONTROLS {
            assert!(part.targets.contains(name), "@{name} is not in the spec's tcp.row");
        }
    }

    /// A row's number is its strip's, whatever is folded away over it, and
    /// three digits stay inside the rail.
    #[test]
    fn a_rows_number_is_its_strips_and_fits_the_rail() {
        let look = Look::fts();
        let tracks = (1..=191).map(|id| track::Track::new(track::TrackId(id), format!("Input {id}")));
        let song = project::ProjectState::from_parts(tracks, []);
        let strips = mixer_view_model::strips(&song, None);
        let at = RowAt {
            rows: RowsFor::Mouse,
            width: 343.0,
            height: 70.0,
            depth: 0,
            selected: false,
            collapsed: false,
            renaming: None,
            hover: None,
        };
        for strip in [&strips[8], &strips[82], &strips[190]] {
            let values = row_values(&look, strip, at);
            let number = (strip.index + 1).to_string();
            let same = |values: Values| values.key() == row_values(&look, strip, at).key();
            assert!(same(values.clone().text("row.number", &number)), "{number}");
            let (size, x) = number_place(&number, 0.0);
            assert!(same(values.num("row.number_size", size.into()).num("row.number_x", x.into())));
            assert!(x >= 0.0 && x + 0.6 * size * number.len() as f32 <= 20.0, "{number}: {size} at {x}");
        }
    }

    #[test]
    fn every_field_the_row_hands_is_one_the_spec_lists_for_it() {
        // Values panics on a field the spec lacks; the page's own list is
        // what a pack may bind.
        let parts = ["tcp.row"].map(|page| ::theme::spec::part(page).expect("the spec's row"));
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        let values = row_values(
            &look,
            &track,
            RowAt {
                rows: RowsFor::Mouse,
                width: 343.0,
                height: 70.0,
                depth: 0,
                selected: false,
                collapsed: false,
                renaming: None,
                hover: None,
            },
        );
        for name in values.named() {
            for part in &parts {
                assert!(
                    part.fields.contains(&name),
                    "the row hands {name}, which the spec doesn't list for {}",
                    part.name
                );
            }
        }
    }
}
