//! The Inspector (Logic's): the selected track, and what's on it as a
//! vertical list in groups. A track with a Signal rig shows the rig's
//! modules (Drive, Amp, Time…), each with its slots and the block the
//! playing patch has in each; any other track its effects chain, grouped by
//! its modules (a mix's Rescue, Tone, Polish), the blocks in no group after.
//!
//! Pressing a module or a slot focuses the browser on it (Logic's Browser
//! Focus): a blue triangle at the list's left edge beside it, the row
//! outlined, and the browser on that module's presets or that slot's
//! kind's presets.

use dioxus::prelude::*;
use signal_performance::layout;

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
}

/// `profile`'s modules and slots as rows, each slot saying the block the
/// playing patch has in it, each focusing the browser there.
#[must_use]
pub fn rig_rows(profile: &signal_performance::Profile) -> Vec<Row> {
    let laid = if profile.layout.is_empty() {
        layout::guitar()
    } else {
        profile.layout.clone()
    };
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
    for module in laid {
        let place = browser::Place::at(RIG).inside(&module.name);
        rows.push(Row {
            focus: Some(browser::Focus {
                place: place.clone(),
                label: format!("{} · {}", profile.name, module.name),
            }),
            label: module.name.clone(),
            detail: String::new(),
            colour: Some(module.colour.clone()),
            group: true,
            off: false,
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
                off: block.is_none_or(|block| block.bypass),
            });
        }
    }
    rows
}

/// `chain`'s blocks as rows, by layer: each module a group with its blocks,
/// then the blocks in none.
#[must_use]
pub fn chain_rows(chain: &signal::Chain) -> Vec<Row> {
    let mut rows = Vec::new();
    for layer in &chain.lanes {
        for module in &layer.modules {
            rows.push(Row {
                focus: None,
                label: module.name.clone(),
                detail: String::new(),
                colour: None,
                group: true,
                off: module.bypass,
            });
            rows.extend(
                layer
                    .blocks
                    .iter()
                    .filter(|block| block.module.as_deref() == Some(module.id.as_str()))
                    .map(block_row),
            );
        }
        let loose: Vec<&signal::Block> = layer.blocks.iter().filter(|block| block.module.is_none()).collect();
        if !loose.is_empty() {
            if !layer.modules.is_empty() {
                rows.push(Row {
                    focus: None,
                    label: "Ungrouped".to_owned(),
                    detail: String::new(),
                    colour: None,
                    group: true,
                    off: false,
                });
            }
            rows.extend(loose.into_iter().map(block_row));
        }
    }
    rows
}

/// One block of a chain: a plug-in by its name, focusing the browser on its
/// presets; one of Signal's own by its kind.
fn block_row(block: &signal::Block) -> Row {
    let (label, detail, focus) = match &block.kind {
        signal::BlockKind::Plugin(plugin) => {
            let place = browser::Place::at(PLUGINS).inside(&format!("{PLUGIN}{}", block.kind.processor()));
            let label = if block.name.is_empty() {
                plugin.name.clone()
            } else {
                block.name.clone()
            };
            (
                label.clone(),
                format!("{:?}", plugin.format).to_uppercase(),
                Some(browser::Focus { place, label }),
            )
        }
        signal::BlockKind::Signal(kind) => (
            if block.name.is_empty() { kind.clone() } else { block.name.clone() },
            kind.clone(),
            None,
        ),
    };
    Row {
        focus,
        label,
        detail,
        colour: None,
        group: false,
        off: block.bypass,
    }
}

/// The Inspector panel.
#[component]
pub fn InspectorPanel() -> Element {
    let screen: Screen = use_context();
    let mut focus = screen.browse_focus;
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
    drop(project);
    let focused = focus();
    rsx! {
        document::Style { ".fts-inspect-row:hover {{ background: #22242a; }}" }
        div { "data-inspector": "", style: "width:100%; height:100%; display:flex; flex-direction:column; background:{GROUND}; color:{TEXT}; font-size:12px; min-width:0; min-height:0;",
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
                for (n, row) in rows.into_iter().enumerate() {
                    {
                        let on = row.focus.is_some() && row.focus == focused;
                        let pick = row.focus.clone();
                        let edge = row.colour.clone().unwrap_or_else(|| RULE.to_owned());
                        let (weight, ink, inset, size) = if row.group { (600, TEXT, 0, 12) } else { (400, if row.off { FAINT } else { TEXT }, 14, 12) };
                        let outline = if on { FOCUS } else { "transparent" };
                        let (left, above) = (inset + 6, if row.group { 6 } else { 1 });
                        rsx! {
                            div {
                                key: "{n}",
                                class: "fts-inspect-row",
                                "data-inspector-row": "{row.label}",
                                "data-focused": "{on}",
                                style: "position:relative; min-height:24px; display:flex; align-items:center; gap:7px; padding:0 8px 0 {left}px; margin-top:{above}px; \
                                        border-radius:5px; border:1px solid {outline}; cursor:pointer;",
                                onclick: move |_| {
                                    if let Some(place) = pick.clone() {
                                        focus.set(Some(place));
                                    }
                                },
                                // The browser's focus: the triangle at the list's edge.
                                if on {
                                    svg { width: "7", height: "10", view_box: "0 0 7 10", style: "position:absolute; left:-11px; width:7px; height:10px;",
                                        path { d: "M0 0 7 5 0 10z", fill: FOCUS }
                                    }
                                }
                                div { style: "flex:none; width:3px; height:14px; border-radius:2px; background:{edge};" }
                                span { style: "flex:0 1 auto; min-width:0; font-weight:{weight}; font-size:{size}px; color:{ink}; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{row.label}" }
                                if !row.detail.is_empty() {
                                    span { style: "flex:1 1 auto; min-width:0; text-align:right; color:{DIM}; font-size:11px; white-space:nowrap; overflow:hidden; text-overflow:ellipsis;", "{row.detail}" }
                                }
                            }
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
