//! One strip, all of it: its level, pan and sends to slide, and its effects
//! to open and to switch off.

use dioxus::prelude::*;
use effect_chains::{EffectsAction, Owner};
use mixer::{MixerAction, StripId};
use mixer_view_model::{Edit as Asked, FxRow, db_label, fader, fx_rows, gesture, inserts, master, strips};
use parameters::{Holder, Normalized, Parameter};
use project::{ProjectAction, ProjectState};
use routing::{RoutingAction, SendId};
use signal::ChainAction;

use crate::Touch;
use crate::effect::EffectPage;
use crate::frame::{Frame, FxDepth, FxPlace, beside};
use crate::icon::{I, Icon};
use crate::slide::{Slide, Slides};

/// Where the FX page is; an [`crate::EffectWindow`] has one of its own.
#[derive(Clone, Copy)]
pub(crate) struct Fx(pub Signal<FxPlace>);

impl Fx {
    /// To `at` on the same strip.
    pub fn go(self, at: FxDepth) {
        let Fx(mut fx) = self;
        fx.write().at = at;
    }

    /// To all of `strip`; to none, an effect's window goes away.
    pub fn show(self, strip: Option<StripId>) {
        let Fx(mut fx) = self;
        fx.set(FxPlace { strip, at: FxDepth::All });
    }
}

/// A strip, or one of its effects.
#[component]
pub(crate) fn FxPage(width: f64) -> Element {
    let Fx(fx) = use_context();
    let FxPlace { strip, at } = fx();
    let Some(id) = strip else { return rsx! {} };
    match at {
        FxDepth::Effect { block, .. } => rsx! { EffectPage { key: "{block.0}", strip: id, id: block, width } },
        // This page has no macros.
        FxDepth::All | FxDepth::Macro(_) => rsx! { StripPage { key: "{id:?}", id, width } },
    }
}

/// A level into a bus.
#[derive(Debug, Clone, PartialEq)]
pub struct Into {
    pub id: SendId,
    pub name: String,
    pub gain: f64,
    pub muted: bool,
}

/// A strip as its page shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Whole {
    pub name: String,
    pub colour: Option<String>,
    pub gain: f64,
    pub pan: f64,
    pub muted: bool,
    /// None on the master.
    pub soloed: Option<bool>,
    pub sends: Vec<Into>,
    /// Each as it's set itself, whether or not they're on together.
    pub effects: Vec<FxRow>,
    pub effects_on: bool,
}

/// Whose chain `strip`'s effects are on.
pub fn owner(strip: StripId) -> Owner {
    match strip {
        StripId::Track(track) => Owner::Track(track),
        StripId::Master(_) => Owner::Master,
    }
}

/// How many effects are on `strip`.
pub fn effect_count(project: &ProjectState, strip: StripId) -> usize {
    let chain = project.effects.chain(owner(strip));
    chain.map_or(0, |chain| chain.lanes.iter().map(|layer| layer.blocks.len()).sum())
}

/// `strip`, unless it's gone.
pub fn whole(project: &ProjectState, strip: StripId) -> Option<Whole> {
    let (shown, sends) = match strip {
        StripId::Master(_) => (master(project), Vec::new()),
        StripId::Track(track) => {
            let shown = strips(project, None).iter().find(|shown| shown.id == strip)?.clone();
            let sends = project.routing.sends_from(track).filter_map(|send| {
                Some(Into {
                    id: send.id,
                    name: project.tracks.get(send.to_track_id()?)?.name.clone(),
                    gain: send.gain,
                    muted: send.muted,
                })
            });
            (shown, sends.collect())
        }
    };
    let is_master = matches!(strip, StripId::Master(_));
    let owner = owner(strip);
    let mut effects = fx_rows(project, owner);
    for row in &mut effects {
        row.enabled = project.effects.block(row.slot.0).is_none_or(|(_, _, block)| !block.bypass);
    }
    Some(Whole {
        name: if is_master { "Master".to_owned() } else { shown.name.clone() },
        colour: shown.color.map(|rgb| format!("#{:06x}", rgb & 0xff_ffff)),
        gain: shown.volume,
        pan: shown.pan,
        muted: shown.muted,
        soloed: (!is_master).then_some(shown.soloed),
        sends,
        effects,
        effects_on: project.effects.chain(owner).is_none_or(|chain| !chain.bypass),
    })
}

/// All of `strip`'s effects on, each as it's set itself, or off.
pub fn effects_on(strip: StripId, on: bool) -> ProjectAction {
    ProjectAction::Effects(EffectsAction {
        owner: owner(strip),
        action: ChainAction::BypassChain { bypass: !on },
    })
}

fn solo(strip: StripId, soloed: bool) -> Asked {
    match strip {
        StripId::Track(id) => MixerAction::SetSolo { id, soloed }.into(),
        // The master has no Solo to press.
        StripId::Master(_) => Asked::Together(Vec::new()),
    }
}

/// The pan as every strip has it.
fn pan() -> Parameter {
    parameters::strip::describe(Holder::Master, parameters::strip::PAN).expect("every strip has one")
}

/// Row `id` of `strip`'s page set to `at`, 0 to 1; to where it starts for none.
pub fn slid(strip: StripId, id: &str, at: Option<f64>) -> Option<Asked> {
    let gain = at.map_or(1.0, fader::gain);
    match id.split_once(':') {
        Some(("send", id)) => Some(
            RoutingAction::SetSendLevel {
                id: SendId(id.parse().ok()?),
                gain,
            }
            .into(),
        ),
        None if id == "volume" => Some(gesture::set_volume(strip, gain)),
        None if id == "pan" => {
            let pan = at.map_or(0.0, |at| pan().plain(Normalized::new(at)));
            Some(MixerAction::SetPan { id: strip, pan }.into())
        }
        _ => None,
    }
}

#[component]
pub(crate) fn StripPage(id: StripId, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    // In the frame the top's Back leaves, and the strips are gone through.
    let framed = try_use_context::<Frame>().is_some();
    let shown = use_memo(use_reactive!(|id| whole(&touch.project.read(), id)));
    // Taken away, here or by someone else.
    use_effect(move || {
        if shown.read().is_none() && !framed {
            fx.show(None);
        }
    });
    let step = move |by: isize| fx.show(Some(beside(&touch.project.peek(), id, by)));
    let asked = move |edit: Asked| touch.run.call(edit.into());
    let Some(strip) = shown() else { return rsx! {} };
    let row = width - 24.0;
    let pan = pan();
    let count = strip.effects.len();
    rsx! {
        div { class: "st-in", "data-touch-whole": "{strip.name}",
            div { class: "st-in-head",
                if framed {
                    button { class: "st-step", "data-touch": "strip-before", aria_label: "The strip before", onclick: move |_| step(-1), Icon { name: I::Out, size: 22 } }
                    span { class: "st-whose", "{strip.name}" }
                    button { class: "st-step", "data-touch": "strip-after", aria_label: "The strip after", onclick: move |_| step(1), Icon { name: I::Into, size: 22 } }
                } else {
                    button { class: "st-up", "data-touch": "back-out", aria_label: "Back to the mixer", onclick: move |_| fx.show(None), Icon { name: I::Out, size: 24 } span { "{strip.name}" } }
                }
                button { class: "st-key m", "data-touch": "mute", aria_label: "Mute", aria_pressed: "{strip.muted}", onclick: move |_| asked(MixerAction::SetMute { id, muted: !strip.muted }.into()), "M" }
                if let Some(soloed) = strip.soloed {
                    button { class: "st-key s", "data-touch": "solo", aria_label: "Solo", aria_pressed: "{soloed}", onclick: move |_| asked(solo(id, !soloed)), "S" }
                }
            }
            div { class: "st-scroll",
                Slides {
                    on_slide: move |(row, at): (String, f64)| if let Some(edit) = slid(id, &row, Some(at)) { asked(edit) },
                    on_reset: move |row: String| if let Some(edit) = slid(id, &row, None) { asked(edit) },
                    Slide { id: "volume", name: "Level", text: "{db_label(strip.gain)} dB", at: fader::position(strip.gain), width: row, colour: strip.colour.clone(), off: strip.muted }
                    Slide { id: "pan", name: "Pan", text: pan.text(strip.pan), at: pan.normalize(strip.pan).get(), centre: 0.5, width: row, colour: strip.colour.clone() }
                    for into in strip.sends {
                        Slide { key: "{into.id.0}", id: "send:{into.id.0}", name: "To {into.name}", text: "{db_label(into.gain)} dB", at: fader::position(into.gain), width: row, off: into.muted }
                    }
                }
                div { class: "st-effects", class: if !strip.effects_on { "st-off" }, "data-touch-effects": "{count}",
                    if count > 0 {
                        AllEffects { of: id, on: strip.effects_on }
                    }
                    for effect in strip.effects {
                        div { key: "{effect.slot.0}", class: "st-effect", class: if !effect.enabled { "off" },
                            button { class: "go", "data-touch-effect": "{effect.name}", onclick: move |_| fx.go(FxDepth::Effect { block: effect.slot, from: None }),
                                span { class: "n", "{effect.name}" }
                                Icon { name: I::Into, size: 20 }
                            }
                            Switch { on: effect.enabled, name: "{effect.name}", on_press: move |()| {
                                let edit = inserts::toggle_bypass(&touch.project.peek(), effect.slot);
                                if let Some(edit) = edit {
                                    asked(edit);
                                }
                            } }
                        }
                    }
                }
            }
        }
    }
}

/// All of a strip's effects at once.
#[component]
pub(crate) fn AllEffects(of: StripId, on: bool) -> Element {
    let touch = use_context::<Touch>();
    rsx! {
        div { class: "st-all",
            span { class: "n", "All effects" }
            Switch { on, name: "Effects", on_press: move |()| touch.run.call(effects_on(of, !on).into()) }
        }
    }
}

/// On, or off: as wide as a thumb.
#[component]
pub(crate) fn Switch(on: bool, name: String, on_press: EventHandler<()>) -> Element {
    rsx! {
        button { class: "st-switch", role: "switch", "data-touch-switch": "{name}", aria_label: "{name}", aria_checked: "{on}", onclick: move |_| on_press.call(()), i {} }
    }
}
