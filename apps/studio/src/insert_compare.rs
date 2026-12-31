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

/// The miniature is a static settings curve. It needs neither an open
/// editor nor a subscription to the audio thread.
pub(crate) fn curve(block: &signal::Block) -> Option<String> {
    let value = |name: &str, default: f64| block.params.get(name).copied().unwrap_or(default);
    let samples = 25;
    let x = |n: usize| n as f64 / (samples - 1) as f64;
    let ys: Vec<f64> = match block.kind.processor().to_string().as_str() {
        "fts:eq" => {
            let hz: Vec<_> = (0..samples).map(|n| 20. * 1000_f64.powf(x(n))).collect();
            eq_view::registered::response(&value, &hz)
                .into_iter()
                .map(|db| 0.5 - db / 36.)
                .collect()
        }
        "fts:comp" => {
            let threshold = value("threshold", -20.);
            let ratio = value("ratio", 4.).max(1.);
            let knee = value("knee", 6.).max(0.);
            let slope = if ratio >= 99.95 { 1. } else { 1. - 1. / ratio };
            (0..samples)
                .map(|n| {
                    let input = 60. * (x(n) - 1.);
                    let over = input - threshold;
                    let above = if over.abs() < knee * 0.5 {
                        (over + knee * 0.5).powi(2) / (2. * knee)
                    } else {
                        over.max(0.)
                    };
                    (slope * above - input) / 60.
                })
                .collect()
        }
        _ => return None,
    };
    use std::fmt::Write;
    let mut path = String::new();
    for (n, y) in ys.into_iter().enumerate() {
        if !y.is_finite() {
            return None;
        }
        let op = if n == 0 { 'M' } else { 'L' };
        write!(path, "{op}{:.1} {:.1}", x(n) * 36., 1. + 14. * y.clamp(0., 1.)).ok()?;
    }
    Some(path)
}

fn reading(samples: u32, cpu: f64) -> String {
    format!("{samples} samples    {cpu:.2} % CPU")
}

#[test]
fn miniature_curves_follow_the_settings() {
    let mut eq = signal::Block::new("1", signal::BlockKind::Signal("eq".into()));
    let flat = curve(&eq).unwrap();
    eq.params.insert("gain_1".into(), -9.);
    let cut = curve(&eq).unwrap();
    assert_ne!(flat, cut);
    assert!(!cut.starts_with("M0.0 8.0"));
    let mut comp = signal::Block::new("2", signal::BlockKind::Signal("comp".into()));
    let compressed = curve(&comp).unwrap();
    comp.params.insert("ratio".into(), 1.);
    assert!(curve(&comp).unwrap().ends_with("L36.0 1.0"));
    assert_ne!(curve(&comp).unwrap(), compressed);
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
    // The track meter includes input and item processing and measures a
    // grouped chain once. Never divide that cost among its blocks.
    let grouped = song.effects.chain(owner).is_some_and(|chain| chain.plain().is_none());
    let total = match owner {
        Owner::Track(id) => screen.platform.hub.as_ref().and_then(|hub| {
            hub.borrow()
                .engine()
                .performance()
                .tracks
                .into_iter()
                .find(|track| track.track == id.0 && track.fx_count > 0)
                .map(|track| reading(track.pdc_samples, track.fx_cpu_pct))
        }),
        _ if !grouped && !rows.is_empty() => rows
            .iter()
            .try_fold((0u32, 0.), |(delay, load), row| {
                costs
                    .get(&row.slot.0)
                    .map(|&(samples, cpu)| (delay.saturating_add(samples), load + cpu))
            })
            .map(|(delay, load)| reading(delay, load)),
        _ => None,
    };
    let total = total.unwrap_or_else(|| "No meter".to_owned());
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
                div {class:"fts-w-row","data-insert-total":"",
                    span {class:"fts-w-row-name",title:"Track totals include input and item effects", "Total FX"}
                    strong {style:"font-variant-numeric:tabular-nums;","{total}"}
                }
                for row in rows {
                    div { key: "{row.slot.0}", class: "fts-w-row",
                        span { class: "fts-w-row-name", "{row.name}" }
                        if let Some(path)=song.effects.block(row.slot.0).and_then(|(_,_,b)|curve(b)){
                            mixer_view::components::rack::Thumbnail{path,width:48.,enabled:row.enabled}
                        }
                        span { class: "fts-w-note", style: "font-variant-numeric:tabular-nums;",
                            {if missing.contains(&row.slot.0) {
                                "Unavailable".to_owned()
                            } else if !row.enabled {
                                "Bypassed".to_owned()
                            } else if let Some((samples, cpu)) = costs.get(&row.slot.0) {
                                reading(*samples,*cpu)
                            } else if grouped {
                                "Grouped · shared meter".to_owned()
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
