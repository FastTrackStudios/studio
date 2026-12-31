//! The Inspector (Logic's): the selected track, and what's on it as a
//! vertical list in groups. A track with a Signal rig shows the rig's
//! modules (Drive, Amp, Time…), each with its slots and the block the
//! playing patch has in each; any other track its effects chain, grouped by
//! its modules (a mix's Rescue, Tone, Polish), the blocks in no group after.
//! Under them, where the track goes: its output, and its sends with their
//! levels.
//!
//! Marks or items selected are above it, each part edited where it's shown:
//! what a mark is to the song, its name, number, place, lane and colour
//! (`mark_manager`); an item's name, notes, colour and lock.
//!
//! Pressing an effect opens its window, as its row over the mixer's strip
//! does; a plug-in's, which has presets to show, on a double click.
//!
//! Pressing a module or a slot focuses the browser on it (Logic's Browser
//! Focus): a blue triangle at the list's left edge beside it, the row
//! outlined, and the browser on that module's presets or that slot's
//! kind's presets.
//!
//! The dots at a row's end (and the right button on it) open what can be done
//! with its group: made, named, put in order, switched off, taken apart
//! ([`groups`]).

pub mod groups;

use std::rc::Rc;

use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;

use groups::Of;

use crate::browse::{PLUGIN, PLUGINS, RIG};
use crate::screen::Screen;

const GROUND: &str = "#18191c";
const RULE: &str = "#2a2c31";
const TEXT: &str = "#e5e7eb";
const DIM: &str = "#8b9099";
const FAINT: &str = "#5d6169";
const FOCUS: &str = "#4c8dff";

/// One row of the list: a group, or what's in one.
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    /// What a press focuses the browser on (its place under the rig), if
    /// anything.
    pub focus: Option<browser::Focus>,
    pub label: String,
    /// What's in it now (a slot's block), dim beside it.
    pub detail: String,
    /// `#rrggbb`: a group's colour, along its edge.
    pub colour: Option<String>,
    /// A group's heading, or one of its members.
    pub group: bool,
    /// Switched off.
    pub off: bool,
    /// The effect it is, whose window it opens.
    pub opens: Option<effect_chains::BlockId>,
    /// What its menu is about, if it has one.
    pub of: Option<Of>,
}

impl Row {
    /// What's in the group above it, `detail` beside it.
    fn member(label: String, detail: String, off: bool) -> Row {
        Row {
            focus: None,
            label,
            detail,
            colour: None,
            group: false,
            off,
            opens: None,
            of: None,
        }
    }

    /// A group's heading.
    fn heading(label: impl Into<String>) -> Row {
        Row {
            group: true,
            ..Row::member(label.into(), String::new(), false)
        }
    }
}

/// Where `track` goes, as rows: its output, then each of its sends with its
/// level.
#[must_use]
pub fn goes_rows(project: &project::ProjectState, track: track::TrackId) -> Vec<Row> {
    use mixer_view_model::{db_label, output, sends};
    let way_out = match output::output(project, track) {
        output::Output::Bus { send, .. } | output::Output::Card { send, .. } => Some(send),
        output::Output::Parent | output::Output::Nowhere => None,
    };
    let mut rows = vec![
        Row::heading("Output"),
        Row::member(output::label(project, track), String::new(), false),
    ];
    let sends: Vec<Row> = sends::out_of(project, track)
        .into_iter()
        .filter(|send| Some(send.id) != way_out)
        .map(|send| {
            let level = if send.audio {
                format!("{} dB", db_label(send.gain))
            } else {
                "MIDI".to_owned()
            };
            Row::member(send.name, level, send.muted)
        })
        .collect();
    if !sends.is_empty() {
        rows.push(Row::heading("Sends"));
        rows.extend(sends);
    }
    rows
}

/// `profile`'s modules and slots as rows, each slot saying the block the
/// playing patch has in it, each focusing the browser there.
#[must_use]
pub fn rig_rows(profile: &signal_performance::Profile) -> Vec<Row> {
    let playing = profile
        .stacks
        .iter()
        .find(|stack| stack.id == profile.playing.stack)
        .and_then(|stack| stack.patches.iter().find(|patch| patch.id == profile.playing.patch))
        .map(|patch| {
            patch
                .chain
                .lanes
                .iter()
                .flat_map(|lane| lane.blocks.iter())
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut rows = Vec::new();
    for module in profile.groups() {
        let kept_off = profile.group_is_off(&module.name);
        let place = browser::Place::at(RIG).inside(&module.name);
        rows.push(Row {
            focus: Some(browser::Focus {
                place: place.clone(),
                label: format!("{} · {}", profile.name, module.name),
            }),
            label: module.name.clone(),
            detail: if kept_off { "off".to_owned() } else { String::new() },
            colour: Some(module.colour.clone()),
            group: true,
            off: kept_off,
            opens: None,
            of: Some(Of::RigGroup(module.name.clone())),
        });
        for slot in &module.slots {
            let block = playing.iter().find(|block| slot.blocks.contains(&block.id));
            rows.push(Row {
                focus: Some(browser::Focus {
                    place: place.inside(&format!("slot:{}", slot.name)),
                    label: format!("{} · {} · {}", profile.name, module.name, slot.name),
                }),
                label: slot.name.clone(),
                detail: block.map_or_else(|| "empty".to_owned(), |block| block.name.clone()),
                colour: Some(module.colour.clone()),
                group: false,
                off: kept_off || block.is_none_or(|block| block.bypass),
                opens: None,
                of: Some(Of::RigSlot(signal_performance::SlotAt {
                    group: module.name.clone(),
                    slot: slot.name.clone(),
                })),
            });
        }
    }
    rows
}

/// `chain`'s blocks as rows, by layer: each module a group with its blocks,
/// in the order they're heard, then the blocks in none.
#[must_use]
pub fn chain_rows(chain: &signal::Chain) -> Vec<Row> {
    let mut rows = Vec::new();
    for layer in &chain.lanes {
        for module in groups::in_order(layer) {
            rows.push(Row {
                off: module.bypass,
                detail: if module.bypass { "off".to_owned() } else { String::new() },
                of: Some(Of::Group {
                    layer: layer.name.clone(),
                    module: module.id.clone(),
                }),
                ..Row::heading(module.name.clone())
            });
            rows.extend(layer.module_blocks(&module.id).map(|block| {
                let row = block_row(layer, block);
                Row {
                    off: row.off || module.bypass,
                    ..row
                }
            }));
        }
        let loose: Vec<&signal::Block> = layer.blocks.iter().filter(|block| block.module.is_none()).collect();
        if !loose.is_empty() {
            if !layer.modules.is_empty() {
                rows.push(Row::heading("Ungrouped"));
            }
            rows.extend(loose.into_iter().map(|block| block_row(layer, block)));
        }
    }
    rows
}

/// One block of a chain by its name, as its row over the mixer's strip has
/// it: a plug-in with its format, focusing the browser on its presets.
fn block_row(layer: &signal::Layer, block: &signal::Block) -> Row {
    let label = mixer_view_model::inserts::block_name(block);
    let (detail, focus) = match &block.kind {
        signal::BlockKind::Plugin(plugin) => {
            let place = browser::Place::at(PLUGINS).inside(&format!("{PLUGIN}{}", block.kind.processor()));
            (
                format!("{:?}", plugin.format).to_uppercase(),
                Some(browser::Focus {
                    place,
                    label: label.clone(),
                }),
            )
        }
        signal::BlockKind::Signal(_) => (String::new(), None),
    };
    Row {
        focus,
        opens: block.id.parse().ok().map(effect_chains::BlockId),
        of: Some(Of::Block {
            layer: layer.name.clone(),
            block: block.id.clone(),
        }),
        ..Row::member(label, detail, block.bypass)
    }
}

/// A row's menu, open at `at` in the panel, `room` big.
#[derive(Debug, Clone, PartialEq)]
struct Opened {
    of: Of,
    at: (f64, f64),
    room: (f64, f64),
}

/// `edits` done as one step, or why not, said where refusals are.
fn run(screen: &Screen, edits: Result<Vec<project::ProjectAction>, String>) {
    match edits {
        Ok(edits) if edits.is_empty() => {}
        Ok(edits) => screen.run_actions(edits.into_iter().filter_map(crate::studio::named).collect()),
        Err(why) => {
            let mut refused = screen.refused;
            refused.set(Some(why));
        }
    }
}

/// A group's name being typed in its row: Enter or leaving it keeps it,
/// Escape doesn't.
#[component]
fn NameField(name: String, on_name: EventHandler<Option<String>>) -> Element {
    let mut typed = use_signal(|| name);
    let mut told = use_signal(|| false);
    let mut tell = move |name: Option<String>| {
        if !told.replace(true) {
            on_name.call(name);
        }
    };
    let keys_home = try_use_context::<components::WindowKeys>();
    use_drop(move || {
        if let Some(home) = keys_home {
            home.0.call(());
        }
    });
    rsx! {
        input {
            "data-inspector-name": "",
            value: "{typed}",
            style: "flex:1 1 0; min-width:0; height:20px; padding:0 5px; border:1px solid {FOCUS}; border-radius:4px; background:#0f1012; color:{TEXT}; font-family:inherit; font-size:12px;",
            onmounted: move |event| async move {
                // A field that can't take the focus is still pressed to type in.
                let _ = event.data().set_focus(true).await;
            },
            onclick: move |event| event.stop_propagation(),
            oninput: move |event| typed.set(event.value()),
            onblur: move |_| tell(Some(typed())),
            onkeydown: move |event| {
                event.stop_propagation();
                match event.key().to_string().as_str() {
                    "Enter" => tell(Some(typed())),
                    "Escape" => tell(None),
                    _ => {}
                }
            },
        }
    }
}

/// The marks and items selected in this window, edited.
#[component]
fn Selected() -> Element {
    let screen: Screen = use_context();
    let project = screen.project.read().clone();
    let marks = crate::bays::chosen_marks(&screen, &project);
    let items = screen.timeline.read().presence.items.clone();
    let values = timeline_view_model::clip_menu::Properties::read(&project, &items);
    let (running, editing) = (screen.clone(), screen.clone());
    // Applied or cancelled, an item's page starts again from what it is.
    let mut again = use_signal(|| 0);
    let rule = format!("flex:none; border-bottom:1px solid {RULE};");
    rsx! {
        if !marks.is_empty() {
            window_parts::Parts {}
            style { {mark_manager::STYLE} }
            div { style: "{rule}", "data-inspected": "marks",
                mark_manager::MarkEditor { project, rows: marks, execute: move |actions| running.run_actions(actions) }
            }
        }
        if let Some(values) = values {
            div { style: "{rule}", "data-inspected": "items",
                timeline_view::ItemProperties {
                    key: "{items:?}-{again}",
                    values,
                    done: move |edit: Option<timeline_view_model::Edit>| {
                        again += 1;
                        if let Some(edit) = edit {
                            editing.run(edit);
                        }
                    },
                }
            }
        }
    }
}

/// The Inspector panel.
#[component]
pub fn InspectorPanel() -> Element {
    let screen: Screen = use_context();
    let mut focus = screen.browse_focus;
    let mut opened = use_signal(|| None::<Opened>);
    let mut naming = use_signal(|| None::<Of>);
    let mut panel = use_signal(|| None::<Rc<MountedData>>);
    let track = screen.timeline.read().presence.tracks.first().copied();
    let project = screen.project.read();
    let name = track.and_then(|id| project.tracks.get(id).map(|track| track.name.clone()));
    let rig = track.and_then(|id| studio_engine::rig::profile_on(&project, id));
    let rows = match (&rig, track) {
        (Some(profile), _) => rig_rows(profile),
        (None, Some(id)) => project
            .effects
            .chain(effect_chains::Owner::Track(id))
            .map(chain_rows)
            .unwrap_or_default(),
        (None, None) => Vec::new(),
    };
    let menu = track
        .zip(opened())
        .map(|(track, open)| (groups::menu(&project, track, &open.of), open, track));
    let goes = track
        .filter(|_| name.is_some())
        .map(|id| goes_rows(&project, id))
        .unwrap_or_default();
    drop(project);
    let focused = focus();
    let accent = theme::current::use_look().chrome.accent.css();
    // Where in the panel the pointer is, then the menu there.
    let open_menu = move |of: Of, at: (f64, f64)| {
        spawn(async move {
            let Some(panel) = panel.peek().clone() else { return };
            let Ok(rect) = panel.get_client_rect().await else { return };
            opened.set(Some(Opened {
                of,
                at: (at.0 - rect.origin.x, at.1 - rect.origin.y),
                room: (rect.size.width, rect.size.height),
            }));
        });
    };
    let picking = screen.clone();
    rsx! {
        document::Style {
            ".fts-inspect-row[data-pressed-for]:hover {{ background: #22242a; }} .fts-inspect-more {{ color: {FAINT}; }} .fts-inspect-more:hover {{ color: {TEXT}; background: {RULE}; }}"
        }
        div { "data-inspector": "", onmounted: move |event| panel.set(Some(event.data())), style: "position:relative; width:100%; height:100%; display:flex; flex-direction:column; background:{GROUND}; color:{TEXT}; font-size:12px; min-width:0; min-height:0;",
            Selected {}
            div { style: "flex:none; height:30px; display:flex; align-items:center; gap:6px; padding:0 10px; border-bottom:1px solid {RULE};",
                span { style: "font-weight:600;", "Track:" }
                span { style: "flex:1 1 auto; min-width:0; color:{DIM}; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{name.clone().unwrap_or_else(|| \"No track selected\".to_owned())}" }
            }
            if let Some(profile) = &rig {
                div { style: "flex:none; padding:6px 10px 2px; color:{FAINT}; font-size:11px;", "{profile.name}" }
            }
            div { style: "flex:1 1 0; min-height:0; overflow-y:scroll; padding:4px 6px 8px 12px;",
                if rows.is_empty() {
                    div { style: "padding:8px 2px; color:{FAINT};", if track.is_some() { "No effects on this track" } else { "Select a track" } }
                }
                for (n, row) in rows.into_iter().chain(goes).enumerate() {
                    {
                        let on = row.focus.is_some() && row.focus == focused;
                        let pick = row.focus.clone();
                        let edge = row.colour.clone().unwrap_or_else(|| RULE.to_owned());
                        let (weight, ink, inset, size) = match (row.group, row.off) {
                            // A heading with a colour is a rig's module, pressed as one.
                            (true, off) if row.colour.is_some() => (600, if off { FAINT } else { TEXT }, 0, 12),
                            (true, _) => (600, DIM, 0, 11),
                            (false, true) => (400, FAINT, 6, 12),
                            (false, false) => (400, TEXT, 6, 12),
                        };
                        let opens = row.opens;
                        let pressed_for = match (&row.focus, opens) {
                            (Some(_), Some(_)) => Some("Its presets, in the browser. Double-click opens its window"),
                            (Some(_), None) => Some("Its presets, in the browser"),
                            (None, Some(_)) => Some("Opens its window"),
                            (None, None) => None,
                        };
                        let cursor = if pressed_for.is_some() { "pointer" } else { "default" };
                        let (press, twice) = (screen.clone(), screen.clone());
                        let outline = if on { FOCUS } else { "transparent" };
                        let (light, lit) = if row.off { (FAINT, "transparent") } else { (accent.as_str(), accent.as_str()) };
                        let named = row.of.clone().filter(|of| naming.read().as_ref() == Some(of));
                        let (of, right_of) = (row.of.clone(), row.of.clone());
                        let naming_on = screen.clone();
                        let (left, above) = (inset + 6, if row.group { 6 } else { 1 });
                        rsx! {
                            div {
                                key: "{n}",
                                class: "fts-inspect-row",
                                "data-inspector-row": "{row.label}",
                                "data-focused": "{on}",
                                "data-pressed-for": pressed_for,
                                title: pressed_for,
                                style: "position:relative; min-height:24px; display:flex; align-items:center; gap:7px; padding:0 8px 0 {left}px; margin-top:{above}px; \
                                        border-radius:5px; border:1px solid {outline}; cursor:{cursor};",
                                onmousedown: move |event| {
                                    if event.trigger_button() == Some(MouseButton::Secondary)
                                        && let Some(of) = right_of.clone()
                                    {
                                        let at = event.client_coordinates();
                                        open_menu(of, (at.x, at.y));
                                    }
                                },
                                onclick: move |_| match (pick.clone(), opens) {
                                    (Some(place), _) => focus.set(Some(place)),
                                    (None, Some(block)) => press.open_listed_effect(block),
                                    (None, None) => {}
                                },
                                ondoubleclick: move |_| {
                                    if let Some(block) = opens {
                                        twice.open_listed_effect(block);
                                    }
                                },
                                // The browser's focus: the triangle at the list's edge.
                                if on {
                                    svg { width: "7", height: "10", view_box: "0 0 7 10", style: "position:absolute; left:-11px; width:7px; height:10px;",
                                        path { d: "M0 0 7 5 0 10z", fill: FOCUS }
                                    }
                                }
                                // An effect's light, as its row over the strip has it; a rig's
                                // module and slots its colour.
                                if opens.is_some() {
                                    div { style: "flex:none; width:7px; height:7px; border-radius:50%; box-sizing:border-box; border:1px solid {light}; background:{lit};" }
                                } else if row.colour.is_some() {
                                    div { style: "flex:none; width:3px; height:14px; border-radius:2px; background:{edge};" }
                                }
                                if let Some(of) = named {
                                    NameField {
                                        name: row.label.clone(),
                                        on_name: move |name: Option<String>| {
                                            naming.set(None);
                                            if let (Some(track), Some(name)) = (track, name) {
                                                let edits = groups::named(&naming_on.project.peek(), track, &of, &name);
                                                run(&naming_on, edits);
                                            }
                                        },
                                    }
                                } else {
                                    span { style: "flex:0 1 auto; min-width:0; font-weight:{weight}; font-size:{size}px; color:{ink}; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{row.label}" }
                                    span { style: "flex:1 1 auto; min-width:0; text-align:right; color:{DIM}; font-size:11px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{row.detail}" }
                                }
                                if let Some(of) = of {
                                    div {
                                        class: "fts-inspect-more",
                                        "data-inspector-more": "{row.label}",
                                        title: "Its group",
                                        style: "flex:none; width:20px; height:20px; margin-right:-6px; border-radius:4px; display:flex; align-items:center; justify-content:center; cursor:pointer;",
                                        onclick: move |event| {
                                            event.stop_propagation();
                                            let at = event.client_coordinates();
                                            open_menu(of.clone(), (at.x, at.y));
                                        },
                                        ondoubleclick: move |event| event.stop_propagation(),
                                        svg { width: "12", height: "12", view_box: "0 0 12 12", fill: "currentColor",
                                            circle { cx: "2", cy: "6", r: "1.1" }
                                            circle { cx: "6", cy: "6", r: "1.1" }
                                            circle { cx: "10", cy: "6", r: "1.1" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if let Some((rows, open, track)) = menu {
                components::Menu {
                    key: "{open.of:?}",
                    rows: mixer_view::components::strip_list::menu_rows(&rows),
                    left: open.at.0,
                    top: open.at.1,
                    width: (open.room.0 - 12.0).clamp(150.0, 240.0),
                    room: open.room,
                    on_pick: move |n: usize| {
                        let Some(Some(asked)) = mixer_view_model::list::edits(&rows).get(n).copied() else { return };
                        let done = groups::picked(&picking.project.peek(), track, &open.of, asked.clone());
                        let (edits, name) = match done {
                            Ok((edits, name)) => (Ok(edits), name),
                            Err(why) => (Err(why), None),
                        };
                        run(&picking, edits);
                        naming.set(name);
                    },
                    on_close: move |()| opened.set(None),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_on_a_track_focuses_the_browser_on_its_presets() {
        let id = plugin_host::PluginId::parse("clap:com.fabfilter.pro-q.4").unwrap();
        let chain = signal::Chain::serial("", vec![signal::Block::new("7", signal::BlockKind::from_processor(&id, "Pro-Q 4"))]);
        let rows = chain_rows(&chain);
        let row = rows.iter().find(|row| row.label == "Pro-Q 4").expect("Pro-Q 4 by its name");
        let focus = row.focus.as_ref().expect("it focuses the browser");
        assert_eq!(
            focus.place,
            browser::Place::at(PLUGINS).inside("plugin:clap:com.fabfilter.pro-q.4"),
            "its presets under Plug-ins"
        );
    }

    /// One of ours is named as the mixer names it, and opens its window: it
    /// has no presets of its own in the browser.
    #[test]
    fn one_of_our_effects_opens_its_window() {
        let id = plugin_host::PluginId::parse("fts:bass-enhancer").unwrap();
        let mut block = signal::Block::new("7", signal::BlockKind::from_processor(&id, ""));
        block.bypass = true;
        let rows = chain_rows(&signal::Chain::serial("", vec![block]));
        let [row] = &rows[..] else { panic!("{rows:?}") };
        assert_eq!((row.label.as_str(), row.detail.as_str(), row.off), ("Bass enhancer", "", true));
        assert_eq!((row.focus.clone(), row.opens), (None, Some(effect_chains::BlockId(7))));
    }

    #[test]
    fn a_track_says_where_it_goes_and_what_it_sends() {
        use track::{Track, TrackId};
        let tracks = [(1, "Kick"), (2, "Verb")].map(|(id, name)| Track::new(TrackId(id), name));
        let song = project::ProjectState::from_parts(tracks, []);
        let labels = |rows: &[Row]| rows.iter().map(|row| format!("{} {}", row.label, row.detail)).collect::<Vec<_>>();
        let alone = labels(&goes_rows(&song, TrackId(1)));
        assert_eq!(alone.len(), 2, "its output: {alone:?}");
        let mixer_view_model::Edit::Project(add) = mixer_view_model::sends::add(&song, TrackId(1), TrackId(2)) else {
            panic!("one action")
        };
        let sent = labels(&goes_rows(&song.apply(&add).expect("sent"), TrackId(1)));
        assert_eq!(sent[2..], ["Sends ", "Verb 0.0 dB"]);
    }

    #[test]
    fn a_rig_is_its_modules_each_with_its_slots_and_each_focuses_the_browser_there() {
        let profile = signal_performance::worship_guitar("");
        let rows = rig_rows(&profile);
        let drive = rows.iter().position(|row| row.group && row.label == "Drive").expect("Drive");
        assert!(!rows[drive + 1].group, "its slots under it");
        assert_eq!(
            rows[drive].focus.as_ref().map(|focus| focus.place.path.clone()),
            Some(vec!["Drive".to_owned()])
        );
        let slot = &rows[drive + 1];
        assert_eq!(
            slot.focus.as_ref().map(|focus| focus.place.path.len()),
            Some(2),
            "a slot: its module, then itself"
        );
        assert!(!slot.detail.is_empty(), "the block the patch has in it, or empty");
        assert!(
            rows.iter().any(|row| !row.group && row.detail != "empty"),
            "the worship guitar's patch fills some slots"
        );
    }
}
