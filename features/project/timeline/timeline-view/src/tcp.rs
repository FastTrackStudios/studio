//! The track control panel: each track's row and each envelope lane's row,
//! drawn by the look's pages (`tcp.row`, `tcp.envelope`, `tcp.empty`).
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
use mixer_view_model::input::record_input_name;

use mixer_store::{run, use_execute, use_live_track, use_meters, use_strips, use_track_store};

use timeline_lanes::painted::{self, picture, place};
use crate::prelude::*;
use project::ProjectState;
use timeline::Timeline;

/// How far a folder level indents a row's name, px.
const INDENT: f32 = 10.0;

/// The track panel's width: the pack's `tcp.row` as it drew it.
#[must_use]
pub fn panel_width(look: &Look) -> f32 {
    look.pages.theme_of("tcp.row").and_then(|t| t.authored_size("tcp.row")).map_or(343.0, |(w, _)| w as f32)
}

/// A row's height when nothing says otherwise: the pack's `tcp.row` as
/// drawn, less the line under it.
#[must_use]
pub fn row_height(look: &Look) -> f32 {
    look.pages.theme_of("tcp.row").and_then(|t| t.authored_size("tcp.row")).map_or(70.0, |(_, h)| h as f32)
}

/// What a row's controls are called in a page (`@name`) and to a script
/// (`data-control`): the same word.
const CONTROLS: &[&str] = &["number", "name", "folder", "arm", "input", "monitor", "volume", "pan", "routing", "fx", "mute", "solo", "phase", "envelopes", "hits", "best-comp", "lanes"];

/// `track`'s fields for `tcp.row`: what the spec lists for it.
pub(crate) fn row_values(look: &Look, track: &Track, at: RowAt<'_>) -> Values {
    let own = track.color.map(painted::rgb);
    let colour = look.track(own);
    let indent = at.depth as f32 * INDENT;
    let number = (at.index + 1).to_string();
    // The number's box, centred in the rail (an em of Inter is about 0.6
    // of the size across a digit).
    let number_w = 0.6 * 11.0 * number.len() as f32;
    let name = match at.renaming {
        Some(typed) => format!("{typed}|"),
        None => track.name.clone(),
    };
    Values::new()
        .text("track.name", &track.name)
        .num("track.number", f64::from(at.index + 1))
        .color("track.color", colour)
        .flag("track.has_color", own.is_some())
        .flag("track.selected", at.selected)
        .flag("track.folder", track.is_folder)
        .flag("track.collapsed", at.collapsed)
        .num("track.depth", f64::from(at.depth))
        .color("track.tint", own.map_or(look.tcp.ground, |_| colour.mix(Color::rgb(0, 0, 0), 0.3)))
        .color("track.band", own.map_or(look.tcp.rail, |_| colour))
        .flag("track.parent_send", track.parent_send)
        .flag("track.mute", track.muted)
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
        .num("track.pan", track.pan.clamp(-1.0, 1.0))
        .num("track.fx", f64::from(track.fx_count))
        .num("track.sends", f64::from(track.send_count))
        .num("track.receives", f64::from(track.receive_count))
        .num("row.indent", f64::from(indent))
        .text("row.number", &number)
        .num("row.number_size", 11.0)
        .num("row.number_x", f64::from(indent + (20.0 - number_w) / 2.0))
        .num("row.number_baseline", f64::from(at.height / 2.0 + 4.0))
        .flag("row.has_number", true)
        .flag("row.icon", false)
        .text("row.name", &name)
        .num("row.name_size", 11.0)
        .text("row.input", &record_input_name(track.record_input))
        .flag("row.renaming", at.renaming.is_some())
        .flag("ui.recording", true)
        .text("ui.hover", at.hover.unwrap_or(""))
        .text("ui.pressed", "")
}

/// Where a row's hit areas are (`@number`, `@mute`…), as the pack's
/// `tcp.row` puts them: what the arrangement publishes for its tools.
pub(crate) fn row_targets(look: &Look, track: &Track, index: u32, height: f32, depth: u32, selected: bool, collapsed: bool) -> Vec<(String, kurbo::Rect)> {
    let at = RowAt { index, height, depth, selected, collapsed, renaming: None, hover: None };
    look.pages.places("tcp.row", (f64::from(panel_width(look)), f64::from(height)), &row_values(look, track, at)).targets
}

/// Where a row is and what it shows beyond its track.
#[derive(Clone, Copy)]
pub(crate) struct RowAt<'a> {
    pub(crate) index: u32,
    pub(crate) height: f32,
    pub(crate) depth: u32,
    pub(crate) selected: bool,
    pub(crate) collapsed: bool,
    pub(crate) renaming: Option<&'a str>,
    pub(crate) hover: Option<&'static str>,
}

/// What an armed row's input list offers, asked as it opens: the sound
/// card's open input channels by name (the first the engine's input 1),
/// the devices it can record from (each with whether it's the one open),
/// and choosing one of them. The app provides it; without one the list
/// offers only "No input".
#[derive(Clone, Copy)]
pub struct Inputs {
    pub names: Callback<(), Vec<String>>,
    pub devices: Callback<(), Vec<(String, bool)>>,
    pub choose_device: Callback<String>,
}

/// How many channel buttons an input list's grid holds a line.
const CHANNELS_A_LINE: usize = 8;

/// An armed row's input list, open under its input field: no input, the
/// open device's channels as a grid of numbers, its stereo pairs (1/2,
/// 3/4…), then the devices to record from. A choice sets the track's input (or opens the device) and
/// shuts the list.
#[component]
fn InputList(track: Track, left: f32, top: f32, width: f32, onchosen: EventHandler<()>) -> Element {
    let execute = use_execute();
    let inputs = try_use_context::<Inputs>();
    let names = inputs.map(|inputs| inputs.names.call(())).unwrap_or_default();
    let devices = inputs.map(|inputs| inputs.devices.call(())).unwrap_or_default();
    let mut choices = mixer_view_model::input::input_choices(&names).into_iter();
    let (none_label, _) = choices.next().expect("no input comes first");
    let channels: Vec<(String, Option<mixer::Input>)> = choices.collect();
    let pairs = mixer_view_model::input::stereo_choices(&names);
    let pair_cell = (width - 2.0) / (CHANNELS_A_LINE / 2) as f32;
    let open = devices.iter().find(|(_, open)| *open).map(|(device, _)| device.clone());
    let cell = (width - 2.0) / CHANNELS_A_LINE as f32;
    let choose = move |input: Option<mixer::Input>, track: Track| {
        move |evt: MouseEvent| {
            evt.stop_propagation();
            run(execute, "input", strip_gesture::choose_input(&track, input));
            onchosen.call(());
        }
    };
    rsx! {
        div {
            "data-input-list": "",
            style: "position:absolute; left:{left}px; top:{top}px; width:{width}px; z-index:50; display:flex; flex-direction:column; \
                    background:#18181b; border:1px solid #3f3f46; font-size:11px; color:#e4e4e7;",
            onmousedown: move |evt: MouseEvent| evt.stop_propagation(),
            onclick: move |evt: MouseEvent| evt.stop_propagation(),
            div {
                "data-input-choice": "none",
                style: "padding:3px 8px; height:15px; cursor:pointer; background:{choice_ground(track.record_input.is_none())};",
                onclick: choose(None, track.clone()),
                "{none_label}"
            }
            if !channels.is_empty() {
                div { style: "padding:3px 8px 1px; height:13px; font-size:10px; color:#a1a1aa; overflow:hidden;", "{open.clone().unwrap_or_default()}" }
                div {
                    style: "display:flex; flex-wrap:wrap;",
                    for (label, input) in channels {
                        {
                            let chosen = track.record_input == input;
                            let number = match input { Some(mixer::Input::Audio { channel }) => channel + 1, _ => 0 };
                            rsx! {
                                div {
                                    key: "{number}",
                                    "data-input-choice": "{number}",
                                    title: "{label}",
                                    style: "width:{cell}px; height:18px; line-height:18px; text-align:center; cursor:pointer; background:{choice_ground(chosen)};",
                                    onclick: choose(input, track.clone()),
                                    "{number}"
                                }
                            }
                        }
                    }
                }
            }
            if !pairs.is_empty() {
                div { style: "padding:3px 8px 1px; height:13px; font-size:10px; color:#a1a1aa;", "Stereo" }
                div {
                    style: "display:flex; flex-wrap:wrap;",
                    for (label, input) in pairs {
                        {
                            let chosen = track.record_input == Some(input);
                            let shown = label.trim_start_matches("Input ").to_owned();
                            rsx! {
                                div {
                                    key: "{shown}",
                                    "data-input-choice": "{shown}",
                                    style: "width:{pair_cell}px; height:18px; line-height:18px; text-align:center; cursor:pointer; background:{choice_ground(chosen)};",
                                    onclick: choose(Some(input), track.clone()),
                                    "{shown}"
                                }
                            }
                        }
                    }
                }
            }
            if !devices.is_empty() {
                div { style: "padding:5px 8px 1px; height:13px; font-size:10px; color:#a1a1aa; border-top:1px solid #3f3f46;", "Record from" }
                for (device, open) in devices {
                    {
                        let choosing = device.clone();
                        rsx! {
                            div {
                                key: "{device}",
                                "data-input-device": "{device}",
                                style: "padding:2px 8px; height:15px; overflow:hidden; cursor:pointer; background:{choice_ground(open)};",
                                onclick: move |evt: MouseEvent| {
                                    evt.stop_propagation();
                                    if let Some(inputs) = inputs {
                                        inputs.choose_device.call(choosing.clone());
                                    }
                                    onchosen.call(());
                                },
                                "{device}"
                            }
                        }
                    }
                }
            }
        }
    }
}

/// An input list's row's ground: the track's own input lit.
fn choice_ground(chosen: bool) -> &'static str {
    if chosen { "#27272a" } else { "transparent" }
}

/// One track's row in the panel, drawn by the pack's `tcp.row`.
///
/// Public so a test, a playground or a design review can photograph a row
/// without a backend behind it.
#[component]
pub fn TrackRow(
    track: Track,
    #[props(default)] index: u32,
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
    /// A folder's editing tools: find its hits; comp its takes as proposed.
    #[props(default)]
    onhits: Option<EventHandler<()>>,
    #[props(default)]
    onbestcomp: Option<EventHandler<()>>,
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
    let at = RowAt { index, height, depth, selected, collapsed, renaming: renaming.as_deref(), hover: hover() };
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
    let strips = mixer_view_model::strips(&project, timeline.as_ref());
    use_strips(store, strips.clone());
    let mut folders = mixer_store::use_folder_state();
    let look = use_look();
    let width = panel_width(&look);
    let height = row_height(&look);

    // Project order, from the view model's rows. Shut folders: the
    // timeline's when there is one, the panel's own when not.
    let folded = timeline.as_ref().map_or_else(|| folders.read().clone(), |timeline| timeline.view.folded.clone());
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
                            index: track.index,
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
    use super::*;

    #[test]
    fn every_control_the_view_listens_on_is_a_hit_area_the_spec_lists_for_the_row() {
        let part = ::theme::spec::part("tcp.row").expect("the spec's row");
        for name in CONTROLS {
            assert!(part.targets.contains(name), "@{name} is not in the spec's tcp.row");
        }
    }

    #[test]
    fn every_field_the_row_hands_is_one_the_spec_lists_for_it() {
        // Values panics on a field the spec lacks; the page's own list is
        // what a pack may bind.
        let part = ::theme::spec::part("tcp.row").expect("the spec's row");
        let look = ::theme::Look::fts();
        let track = Track::new(track::TrackId(1), 0, "Kick");
        let values = row_values(&look, &track, RowAt { index: 0, height: 70.0, depth: 0, selected: false, collapsed: false, renaming: None, hover: None });
        for name in values.named() {
            assert!(part.fields.contains(&name), "the row hands {name}, which the spec doesn't list for tcp.row");
        }
    }
}
