//! The cue editor: a lighting item's clips (what each plays, on which
//! lane, when, at what level) and the show's cues, and a button for each
//! thing a person changes while the show plays: a clip's level, its fades,
//! its speed (a chase's rate), the colour of the cue it plays, and a cue
//! placed on the timeline at the playhead. Every button asks for a
//! contract action ([`model::Change`]: `lighting_item`'s or the show's);
//! the window does it, and the stage shows it from the next DMX frame.
//!
//! Picking a clip is the editor's own (the clip playing is picked until
//! another is pressed).

mod envelope_lane;
pub mod model;

use dioxus::prelude::*;
use lighting_item::ClipId;
use model::{Change, ClipRow, Editor, FADE_STEP, LEVEL_STEP, SWATCHES};

/// Every lighting gesture there is, and its binding; one the engine or the
/// contracts can't do yet says so and why (the page lists them all, so a
/// gap is seen).
pub const GESTURES: &[(&str, &str)] = &[
    ("move a lighting item", "drag it in the arrangement"),
    ("trim a lighting item", "drag its edge"),
    ("split a lighting item", "s at the edit cursor, the item selected"),
    ("copy a lighting item", "alt+drag it"),
    ("a cue's colour", "a swatch, its clip picked (the one playing, else pressed)"),
    ("a clip's level", "level up or down"),
    ("a clip's fades", "fade in or out, longer or shorter"),
    ("a clip's speed", "slower or faster"),
    (
        "a clip's envelopes",
        "pick Level, Size, Rate or Offset and draw its curve over the clip; shift-drag picks points, dragging one moves them together, alt-click takes one away, a double-click takes the curve off",
    ),
    ("a cue placed at the playhead", "press a cue under Place"),
    (
        "a chase's rate",
        "chase slower or faster, the clip whose cue chases picked (its effect's loop length)",
    ),
    (
        "a palette colour",
        "a swatch, a palette colour's clip picked: the entry itself, wherever it's used",
    ),
    (
        "the cue list by hand",
        "GO, Back, Release: a cue taken over the timeline (it takes over what it sets, a dimmer the higher of the two); played by the engine, so filmed in the ignition script, not here",
    ),
];

/// What the editor names, for scripts (`showcase_kit::point`).
pub const POINTING: &[(&str, &str)] = &[
    ("the cue editor", "[data-cue-editor]"),
    ("the clip {name} in the cue editor", "[data-cue-editor] [data-clip-row={name}]"),
    (
        "the {control} button of the cue editor",
        "[data-cue-editor] [data-cue-control={control}]",
    ),
    ("the {name} envelope button", "[data-cue-editor] [data-envelope-param={name}]"),
    ("the clip's envelope", "[data-cue-editor] [data-envelope-lane]"),
    ("the {name} swatch", "[data-cue-editor] [data-swatch={name}]"),
    ("the cue {name} to place", "[data-cue-editor] [data-cue-chip={name}]"),
];

/// The colours the editor is drawn in (the window gives its theme's).
#[derive(Debug, Clone, PartialEq)]
pub struct EditorLook {
    pub ground: String,
    pub ink: String,
    pub faint: String,
    pub rule: String,
    pub accent: String,
}

impl Default for EditorLook {
    fn default() -> Self {
        EditorLook {
            ground: "#16181c".into(),
            ink: "#e8e6e1".into(),
            faint: "#6b6f78".into(),
            rule: "#3a3e46".into(),
            accent: "#4aa3ff".into(),
        }
    }
}

/// The cue editor on `editor` (None: no lighting item to edit, said so).
#[component]
pub fn CueEditor(
    editor: Option<Editor>,
    #[props(default)] look: EditorLook,
    execute: Callback<Change, Result<(), String>>,
    /// The clips other people have picked here, and who.
    #[props(default)]
    others: Vec<(ClipId, theme_widget::Here)>,
    /// The clip picked by hand, for the others.
    #[props(default)]
    on_picked: Option<EventHandler<ClipId>>,
) -> Element {
    let mut picked = use_signal(|| None::<ClipId>);
    let mut refused = use_signal(|| None::<String>);
    let Some(editor) = editor else {
        return rsx! {
            div {
                "data-cue-editor": "none",
                style: "padding:12px; color:{look.faint}; background:{look.ground}; height:100%; box-sizing:border-box; font-size:12px;",
                "No lighting item: put one on a lighting track to edit its cues here."
            }
        };
    };
    let mut run = move |change: Option<Change>| {
        let Some(change) = change else { return };
        match execute.call(change) {
            Ok(()) => refused.set(None),
            Err(why) => refused.set(Some(why)),
        }
    };
    let chosen: Option<ClipRow> = picked()
        .and_then(|id| editor.clips.iter().find(|c| c.id == id))
        .or_else(|| editor.clips.iter().find(|c| c.playing))
        .or_else(|| editor.clips.first())
        .cloned();
    let button = format!(
        "display:inline-block; padding:1px 6px; margin:0 3px 3px 0; border:1px solid {}; border-radius:3px; cursor:pointer; font-size:11px;",
        look.rule
    );
    let rows = editor.clips.iter().map(|row| {
        let id = row.id;
        let on = chosen.as_ref().is_some_and(|c| c.id == id);
        let edge = if on { look.accent.clone() } else { "transparent".to_owned() };
        let dot = row.colour.clone().or_else(|| row.palette.as_deref().and_then(|name| model::palette_css(&editor, name))).unwrap_or_else(|| "#8a8f98".to_owned());
        let level = (row.intensity * 100.0).round();
        let playing = if row.playing { "▸ " } else { "" };
        rsx! {
            div {
                key: "{id.0}",
                "data-clip-row": "{row.name}",
                "data-picked": "{on}",
                "data-playing": "{row.playing}",
                style: "display:flex; flex-direction:row; align-items:center; padding:1px 6px; border:1px solid {edge}; border-radius:3px; cursor:pointer; font-size:11px;",
                onclick: move |_| {
                    picked.set(Some(id));
                    if let Some(told) = on_picked {
                        told.call(id);
                    }
                },
                div { style: "width:10px; height:10px; border-radius:2px; background:{dot}; margin-right:6px;" }
                div { style: "flex:1; white-space:nowrap; overflow:hidden;", "{playing}{row.name}" }
                div { style: "color:{look.faint}; margin-left:6px;", "{row.lane_name} · {row.start:.0}–{row.start + row.length:.0} · {level}%" }
                for (_, who) in others.iter().filter(|(clip, _)| *clip == id) {
                    theme_widget::HereTag { key: "{who.name}", who: who.clone() }
                }
            }
        }
    });
    let controls = chosen.clone().map(|row| {
        let (r, e) = (row.clone(), editor.clone());
        let step = |name: &'static str, change: Change| {
            rsx! { div { "data-cue-control": "{name}", style: "{button}", onclick: move |_| run(Some(change.clone())), "{name}" } }
        };
        let level = (row.intensity * 100.0).round();
        let rate = format!("Speed ×{:.2}", row.speed);
        let chase = row.effects.first().map(|(_, name, bars)| format!("{name}: once every {bars} bars"));
        let palette = row.palette.clone();
        rsx! {
            div {
                "data-cue-controls": "",
                style: "padding:4px 0 0; border-top:1px solid {look.rule}; margin-top:4px;",
                div { style: "font-size:11px; color:{look.faint}; margin-bottom:3px;", "{row.name} on {row.lane_name}" }
                div {
                    span { style: "font-size:11px; margin-right:6px;", "Level {level}%" }
                    {step("level down", model::level(&e, &r, -LEVEL_STEP))}
                    {step("level up", model::level(&e, &r, LEVEL_STEP))}
                }
                div {
                    span { style: "font-size:11px; margin-right:6px;", "Fades {row.fade_in:.1} / {row.fade_out:.1}" }
                    {step("fade in longer", model::fades(&e, &r, FADE_STEP, 0.0))}
                    {step("fade in shorter", model::fades(&e, &r, -FADE_STEP, 0.0))}
                    {step("fade out longer", model::fades(&e, &r, 0.0, FADE_STEP))}
                    {step("fade out shorter", model::fades(&e, &r, 0.0, -FADE_STEP))}
                }
                div {
                    span { style: "font-size:11px; margin-right:6px;", "{rate}" }
                    {step("slower", model::speed(&e, &r, 0.5))}
                    {step("faster", model::speed(&e, &r, 2.0))}
                }
                envelope_lane::EnvelopeLane { editor: e.clone(), row: r.clone(), look: look.clone(), run: move |change| run(Some(change)) }
                if let (Some(chase), Some(slower), Some(faster)) = (chase.clone(), model::chase_rate(&r, 0.5), model::chase_rate(&r, 2.0)) {
                    div {
                        span { style: "font-size:11px; margin-right:6px;", "{chase}" }
                        {step("chase slower", slower)}
                        {step("chase faster", faster)}
                    }
                }
                if let Some(name) = palette.clone() {
                    div { style: "font-size:11px; color:{look.faint}; margin-top:2px;", "Palette colour {name}: recolour it everywhere" }
                }
                if row.cue.is_some() || palette.is_some() {
                    div { style: "margin-top:4px;",
                        for swatch in SWATCHES.iter() {
                            {
                                let change = if palette.is_some() { model::palette(&e, &r, swatch) } else { model::colour(&e, &r, swatch) };
                                rsx! {
                                    div {
                                        key: "{swatch.name}",
                                        "data-swatch": "{swatch.name}",
                                        title: "{swatch.name}",
                                        style: "display:inline-block; width:18px; height:18px; margin:0 4px 3px 0; border-radius:3px; background:{swatch.css}; border:1px solid {look.rule}; cursor:pointer;",
                                        onclick: move |_| run(change.clone()),
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    let chips = editor.cues.iter().map(|chip| {
        let change = model::place(&editor, chip);
        let colour = chip.colour.clone().unwrap_or_else(|| "#8a8f98".to_owned());
        rsx! {
            div {
                key: "{chip.list.0}-{chip.cue.0}",
                "data-cue-chip": "{chip.name}",
                style: "{button} border-left:6px solid {colour};",
                onclick: move |_| run(change.clone()),
                "{chip.name}"
            }
        }
    });
    let hand_name = editor
        .hand
        .and_then(|(list, cue)| editor.cues.iter().find(|c| c.list == list && c.cue == cue))
        .map(|c| c.name.clone())
        .unwrap_or_default();
    let hand_label = if hand_name.is_empty() {
        "nothing taken: the timeline plays".to_owned()
    } else {
        format!("{hand_name} over the timeline")
    };
    let refusal =
        refused().map(|why| rsx! { div { "data-cue-refusal": "", style: "color:#ff6b5e; font-size:12px; padding-top:4px;", "{why}" } });
    rsx! {
        div {
            "data-cue-editor": "",
            style: "height:100%; overflow-y:auto; padding:6px 8px; box-sizing:border-box; background:{look.ground}; color:{look.ink}; font-family:Fira Sans, DejaVu Sans, sans-serif;",
            div { style: "font-size:12px; color:{look.faint}; margin-bottom:2px;", "Place a cue at the playhead" }
            div { style: "padding-bottom:4px; border-bottom:1px solid {look.rule}; margin-bottom:6px;", {chips} }
            div {
                "data-cue-hand": "",
                style: "padding-bottom:4px; border-bottom:1px solid {look.rule}; margin-bottom:6px; font-size:11px;",
                span { style: "color:{look.faint}; margin-right:6px;", "By hand" }
                div { "data-cue-control": "go", style: "{button}", onclick: move |_| run(Some(Change::Hand(show::HandAction::Go))), "GO" }
                div { "data-cue-control": "back", style: "{button}", onclick: move |_| run(Some(Change::Hand(show::HandAction::Back))), "Back" }
                div { "data-cue-control": "release", style: "{button}", onclick: move |_| run(Some(Change::Hand(show::HandAction::Release))), "Release" }
                span { "data-hand-cue": "{hand_name}", style: "margin-left:6px;", "{hand_label}" }
            }
            div { style: "font-weight:700; font-size:13px; margin-bottom:4px;", "Cues on the timeline" }
            {rows}
            {controls}
            {refusal}
        }
    }
}
