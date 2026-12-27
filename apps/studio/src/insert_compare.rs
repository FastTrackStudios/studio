//! A strip's other set of knob values lives only for this song window.
//! Swap settings in the current chain so routing and automation stay in place.
use crate::screen::Screen;
use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use mixer::view::InsertOperation as Op;
use signal::{Chain, ChainAction};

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
    let buttons = "background:#333338;color:#eee;padding:5px 10px;border-radius:4px;border:0;";
    rsx! {
        div{"data-insert-compare":"open",style:"position:absolute;right:18px;bottom:66px;z-index:32;width:440px;max-height:60%;overflow:auto;background:#202024;border:1px solid #46464b;border-radius:6px;box-shadow:0 7px 28px #0009;color:#eee;font-size:13px;padding:14px;",
            onkeydown:move|e|if e.key().to_string()=="Escape"{e.stop_propagation();panel.set(None)},
            div{style:"display:flex;align-items:center;gap:8px;margin-bottom:12px;",
                strong{style:"flex:1;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;","{title} · Inserts"}
                button{"data-store-inserts":"yes",style:buttons,onclick:move |_|store.run_action(action(owner,Op::Store)),"Store A"}
                button{"data-swap-inserts":"yes",style:"{buttons}background:#176cbc;",disabled:!stored,onclick:move |_|swap.run_action(action(owner,Op::Swap)),"A ↔ B"}
                button{style:buttons,onclick:move |_|panel.set(None),"×"}
            }
            for row in rows {
                div{style:"display:flex;gap:8px;padding:6px 0;border-top:1px solid #343439;",
                    span{style:"flex:1;overflow-wrap:anywhere;","{row.name}"}
                    span{style:"color:#bdbdc5;font-variant-numeric:tabular-nums;",
                        {if missing.contains(&row.slot.0){"Unavailable".into()}else if !row.enabled{"Bypassed".into()}else if let Some((samples,cpu))=costs.get(&row.slot.0){format!("{samples} samples    {cpu:.2}% CPU")}else{"No separate meter".into()}}
                    }
                }
            }
        }
    }
}
