//! A strip's other set of knob values lives only for this song window.
//! Swap settings in the current chain so routing and automation stay in place.
use crate::screen::Screen;
use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use mixer::view::InsertOperation as Op;
use signal::{Chain, ChainAction};
use window_parts::{Button, Corner, Tone};

pub fn action(owner: Owner, operation: Op) -> actions::Action {
    let track = if let Owner::Track(id) = owner { Some(id) } else { None };
    mixer::MixerViewAction::CompareInserts { track, operation }.into()
}

fn settings(mut live: Chain, saved: &Chain) -> Option<Chain> {
    if live.lanes.len() != saved.lanes.len() {
        return None;
    }
    live.bypass = saved.bypass;
    for (lane, prior) in live.lanes.iter_mut().zip(&saved.lanes) {
        if lane.name != prior.name || lane.blocks.len() != prior.blocks.len() {
            return None;
        }
        lane.gain_db = prior.gain_db;
        lane.mute = prior.mute;
        for (block, old) in lane.blocks.iter_mut().zip(&prior.blocks) {
            if block.id != old.id || block.kind != old.kind {
                return None;
            }
            block.params.clone_from(&old.params);
            block.algorithm.clone_from(&old.algorithm);
            block.state.clone_from(&old.state);
            block.asset.clone_from(&old.asset);
            block.bypass = old.bypass;
            block.wet = old.wet;
        }
    }
    Some(live)
}
pub fn execute(screen: &Screen, track: Option<track::TrackId>, operation: Op) -> Result<Option<serde_json::Value>, String> {
    let owner = track.map_or(Owner::Master, Owner::Track);
    let mut panel = screen.insert_panel;
    if operation == Op::Close {
        panel.set(None);
        return Ok(None);
    }
    let current = screen
        .project
        .peek()
        .effects
        .chain(owner)
        .cloned()
        .ok_or("No inserts on this strip")?;
    let mut alternates = screen.alternates;
    match operation {
        Op::Store => {
            alternates.write().insert(owner, current);
        }
        Op::Swap => {
            let saved = alternates.peek().get(&owner).cloned().ok_or("Store settings first")?;
            let chain = settings(current.clone(), &saved).ok_or("Inserts changed. Store settings again.")?;
            screen
                .run_request(actions::Action::Effects(EffectsAction {
                    owner,
                    action: ChainAction::ReplaceChain { chain },
                }))
                .map_err(|e| format!("{e:?}"))?;
            alternates.write().insert(owner, current);
        }
        Op::Show => panel.set(Some(owner)),
        Op::Close => unreachable!(),
    }
    Ok(None)
}

#[component]
pub fn Window() -> Element {
    let screen: Screen = use_context();
    let owner = (screen.insert_panel)();
    rsx! {if let Some(owner)=owner {Panel{owner}}}
}
#[component]
fn Panel(owner: Owner) -> Element {
    let screen: Screen = use_context();
    let mut panel = screen.insert_panel;
    let mut tick = use_signal(|| 0usize);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(500)).await;
            tick += 1;
        }
    });
    let _ = tick();
    let costs = screen
        .platform
        .hub
        .as_ref()
        .map(|h| h.borrow().engine().insert_costs())
        .unwrap_or_default();
    let song = screen.project.read();
    let title = if let Owner::Track(id) = owner {
        song.tracks.get(id).map(|t| t.name.clone()).unwrap_or_default()
    } else {
        "Master".into()
    };
    let rows = mixer_view_model::fx_rows(&song, owner);
    let missing = screen.unavailable_slots.read();
    let stored = screen.alternates.read().contains_key(&owner);
    let store = screen.clone();
    let swap = screen.clone();
    crate::screen::use_dialog_keys();
    rsx! {
        Corner {
            title: "{title} · Inserts",
            over: 32,
            onclose: move |()| panel.set(None),
            "data-insert-compare": "open",
            beside: rsx! {
                Button { bar: true, "data-store-inserts": "yes", title: "Keep these inserts as A",
                    onpress: move |()| store.run_action(action(owner, Op::Store)),
                    "Store A"
                }
                Button { bar: true, tone: Tone::Main, "data-swap-inserts": "yes", disabled: !stored, title: "Swap them with A",
                    onpress: move |()| swap.run_action(action(owner, Op::Swap)),
                    "A ↔ B"
                }
            },
            div { class: "fts-w-list",
                for row in rows {
                    div { key: "{row.slot.0}", class: "fts-w-row",
                        span { class: "fts-w-row-name", "{row.name}" }
                        span { class: "fts-w-note", style: "font-variant-numeric:tabular-nums;",
                            {if missing.contains(&row.slot.0) {
                                "Unavailable".to_owned()
                            } else if !row.enabled {
                                "Bypassed".to_owned()
                            } else if let Some((samples, cpu)) = costs.get(&row.slot.0) {
                                format!("{samples} samples    {cpu:.2} % CPU")
                            } else {
                                "No separate meter".to_owned()
                            }}
                        }
                    }
                }
            }
        }
    }
}
