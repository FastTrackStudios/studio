//! The song's mastering section in a thumb's reach: the song with it or
//! without it at one press, and its effects to add, open, switch off and
//! take out. The same on a phone and in a browser.

use dioxus::prelude::*;
use effect_chains::{BlockId, EffectsAction, Owner};
use mixer::StripId;
use mixer_view_model::inserts;
use project::{ProjectAction, ProjectState};
use signal::ChainAction;
use timeline_view_model::Edit;

use crate::Touch;
use crate::frame::{Frame, FxDepth};
use crate::icon::{I, Icon};
use crate::sheet::Sheet;
use crate::strip::{Fx, Switch};

/// What the song goes out through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Through {
    #[default]
    Mix,
    /// The mix still; the section as soon as the song sounds.
    Waits,
    Mastering,
    /// The mix, though the section was asked for: nothing in it plays here.
    Nothing,
}

/// How the host plays the section.
#[derive(Clone, PartialEq)]
pub struct Mastering {
    /// As it's heard, not as it was asked.
    pub through: Through,
    /// How much louder it makes the song, dB: what it's turned down by.
    pub louder_db: Option<f64>,
    /// Hear it (`true`) or the mix.
    pub hear: Callback<bool>,
}

/// What can be added here: the few a master is made with.
const OFFERED: [(&str, &str); 4] = [
    ("fts:eq", "EQ"),
    ("fts:comp", "Compressor"),
    ("fts:saturation", "Saturation"),
    ("fts:master-limiter", "Limiter"),
];

/// What is heard, and what the section does to its loudness, in words.
#[must_use]
pub fn said(through: Through, louder_db: Option<f64>) -> String {
    match through {
        Through::Mix => return String::new(),
        Through::Waits => return "On as soon as the song sounds".to_owned(),
        Through::Nothing => return "You hear the mix: these effects can't play here".to_owned(),
        Through::Mastering => {}
    }
    match louder_db {
        Some(db) if db >= 0.05 => format!("{db:.1} dB louder, played at the mix's loudness"),
        Some(db) if db <= -0.05 => format!("{:.1} dB quieter than the mix", -db),
        Some(_) => "As loud as the mix".to_owned(),
        None => "Played at the mix's loudness".to_owned(),
    }
}

/// An effect of the section as its row shows it.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    block: BlockId,
    id: String,
    layer: String,
    name: String,
    on: bool,
}

fn rows(project: &ProjectState) -> Vec<Row> {
    let Some(chain) = project.effects.chain(Owner::Mastering) else {
        return Vec::new();
    };
    chain
        .lanes
        .iter()
        .flat_map(|lane| lane.blocks.iter().map(move |block| (lane, block)))
        .filter_map(|(lane, block)| {
            Some(Row {
                block: BlockId(block.slot_number()?),
                id: block.id.clone(),
                layer: lane.name.clone(),
                name: inserts::block_name(block),
                on: !block.bypass,
            })
        })
        .collect()
}

/// The section on a sheet of a thumb's pages.
#[component]
pub(crate) fn MasteringSheet(mastering: Option<Mastering>) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let mut frame = use_context::<Frame>();
    let open = use_callback(move |block| {
        frame.shows.set(None);
        frame.open_fx(StripId::MASTER);
        fx.go(FxDepth::Effect { block, from: None });
    });
    rsx! {
        Sheet { name: "Mastering",
            Section { mastering, project: touch.project, run: touch.run, open }
        }
    }
}

/// The section by itself, for a host whose mixer is another page.
#[component]
pub fn MasteringWindow(
    mastering: Option<Mastering>,
    project: ReadSignal<ProjectState>,
    run: Callback<Edit>,
    /// One of its effects pressed.
    open: Callback<BlockId>,
    on_close: Callback<()>,
) -> Element {
    rsx! {
        style { {crate::STYLE} }
        div { class: "st alone", "data-mastering-window": "",
            div { class: "st-sheet-head",
                span { "Mastering" }
                button { "data-touch": "shut", aria_label: "Close", onclick: move |_| on_close.call(()), Icon { name: I::Close, size: 24 } }
            }
            div { class: "st-scroll", Section { mastering, project, run, open } }
        }
    }
}

/// The switch, the section's effects, and the ones to add.
#[component]
fn Section(mastering: Option<Mastering>, project: ReadSignal<ProjectState>, run: Callback<Edit>, open: Callback<BlockId>) -> Element {
    let shown = use_memo(move || rows(&project.read()));
    let act = move |action: ChainAction| {
        let owner = Owner::Mastering;
        run.call(ProjectAction::Effects(EffectsAction { owner, action }).into());
    };
    let add = move |processor: &str| {
        // The song is let go of before it's edited.
        let added = inserts::add(&project.peek(), Owner::Mastering, processor);
        if let Some((_, edit)) = added {
            run.call(edit.into());
        }
    };
    let is_empty = shown.read().is_empty();
    rsx! {
        if let Some(Mastering { through, louder_db, hear }) = mastering {
            div { class: "st-all", "data-touch-mastering": match through { Through::Mix => "false", Through::Waits => "waits", Through::Mastering => "true", Through::Nothing => "nothing" },
                span { class: "n",
                    if is_empty { "Add an effect to hear it" } else { "Hear mastering" }
                    if through != Through::Mix && !is_empty {
                        small { style: "display:block; opacity:.7;", {said(through, louder_db)} }
                    }
                }
                Switch { on: through == Through::Mastering && !is_empty, waits: through == Through::Waits && !is_empty, name: "Hear mastering", on_press: move |()| if !is_empty { hear.call(through == Through::Mix) } }
            }
        } else {
            // A page that only controls: what plays the song is elsewhere.
            div { class: "st-all", "data-touch-mastering": "elsewhere",
                span { class: "n", style: "opacity:.7;", "Heard where the song plays. To play it here, choose Synced, Follow or Full." }
            }
        }
        for Row { block, id, layer, name, on } in shown() {
            {
                let (to, from) = ((layer.clone(), id.clone()), (layer, id.clone()));
                rsx! {
                    div { key: "{id}", class: "st-all", "data-touch-mastered-by": "{name}",
                        button { class: "n", style: "text-align:left;", "data-touch": "mastering-open", onclick: move |_| open.call(block), "{name}" }
                        button { "data-touch": "mastering-remove", aria_label: "Remove {name}", style: "width:44px; height:44px;",
                            onclick: move |_| act(ChainAction::RemoveBlock { layer: from.0.clone(), block: from.1.clone() }),
                            Icon { name: I::Close, size: 18 }
                        }
                        Switch { on, name: name.clone(), on_press: move |()| act(ChainAction::BypassBlock { layer: to.0.clone(), block: to.1.clone(), bypass: on }) }
                    }
                }
            }
        }
        div { class: "st-to", "data-touch-to-in": "Add",
            span { class: "of", "Add" }
            for (processor, name) in OFFERED {
                button { key: "{processor}", "data-touch-to": "{name}", onclick: move |_| add(processor), span { class: "n", "{name}" } }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_it_does_to_the_loudness_is_said_and_that_it_is_taken_off() {
        let on = Through::Mastering;
        assert_eq!(said(on, Some(6.24)), "6.2 dB louder, played at the mix's loudness");
        assert_eq!(said(on, Some(-1.5)), "1.5 dB quieter than the mix");
        assert_eq!(said(on, Some(0.01)), "As loud as the mix");
        assert_eq!(said(on, None), "Played at the mix's loudness");
        assert_eq!(
            said(Through::Waits, None),
            "On as soon as the song sounds",
            "not said to be heard before it is"
        );
        assert!(said(Through::Nothing, Some(6.0)).starts_with("You hear the mix"));
    }

    #[test]
    fn each_effect_offered_is_added_to_the_section_and_to_nothing_else() {
        let mut song = ProjectState::default();
        for (processor, _) in OFFERED {
            let (_, edit) = inserts::add(&song, Owner::Mastering, processor).expect("one of our own");
            let mixer_view_model::Edit::Project(action) = edit else {
                panic!("an edit of the song")
            };
            song = song.apply(&action).expect("added");
        }
        assert_eq!(rows(&song).len(), OFFERED.len());
        assert!(song.effects.chain(Owner::Master).is_none());
    }
}
