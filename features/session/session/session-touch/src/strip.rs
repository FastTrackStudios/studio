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
use crate::macros::{MacrosPage, Side, Sides};
use crate::sheet::Showing;
use crate::slide::{Slide, Slides};

/// Where the FX page is; an [`crate::EffectWindow`] has one of its own.
#[derive(Clone, Copy)]
pub(crate) struct Fx(pub Signal<FxPlace>);

impl Fx {
    /// To `at` on the same strip, which is worked on then.
    pub fn go(self, at: FxDepth) {
        self.uses();
        let Fx(mut fx) = self;
        fx.write().at = at;
    }

    /// To all of `strip`, on the way to another or not; to none, an effect's
    /// window goes away.
    pub fn show(self, strip: Option<StripId>) {
        let Fx(mut fx) = self;
        let used = fx.peek().used.clone();
        fx.set(FxPlace {
            strip,
            at: FxDepth::All,
            used,
        });
    }

    /// To all of `strip`, chosen.
    pub fn choose(self, strip: StripId) {
        let Fx(mut fx) = self;
        let place = fx.peek().chosen(strip);
        fx.set(place);
    }

    /// The strip shown is worked on.
    pub fn uses(self) {
        let Fx(mut fx) = self;
        let strip = fx.peek().strip;
        if let Some(strip) = strip.filter(|strip| fx.peek().used.first() != Some(strip)) {
            fx.write().uses(strip);
        }
    }
}

/// A strip's macros or its effects, or one of them.
#[component]
pub(crate) fn FxPage(width: f64) -> Element {
    let Fx(fx) = use_context();
    let side = use_signal(|| Side::Macros);
    let framed = try_use_context::<Frame>().is_some();
    let FxPlace { strip, at, .. } = fx();
    let Some(id) = strip else { return rsx! {} };
    let name = match at {
        FxDepth::Effect { block, .. } => return rsx! { EffectPage { key: "{block.0}", strip: id, id: block, width } },
        FxDepth::Macro(name) => Some(name),
        FxDepth::All => None,
    };
    // An effect's own window has the effects only.
    if framed && (name.is_some() || side() == Side::Macros) {
        return rsx! { MacrosPage { id, width, name, side } };
    }
    rsx! { StripPage { key: "{id:?}", id, width, side } }
}

/// Whose effects these are. In the frame the top's Back leaves, and the
/// strips are gone through.
#[component]
pub(crate) fn Head(id: StripId, strip: Whole, side: Signal<Side>) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let frame = try_use_context::<Frame>();
    let step = move |by: isize| fx.show(Some(beside(&touch.project.peek(), id, by)));
    rsx! {
        div { class: "st-in-head", class: if frame.is_some() { "st-track-head" },
            if let Some(Frame { mut shows, .. }) = frame {
                button { class: "st-step", "data-touch": "strip-before", aria_label: "The strip before", onclick: move |_| step(-1), Icon { name: I::Out, size: 20 } }
                button { class: "st-whose", "data-touch": "strips", aria_haspopup: "dialog", onclick: move |_| shows.set(Some(Showing::Strips)), "{strip.name}" }
                button { class: "st-step", "data-touch": "strip-after", aria_label: "The strip after", onclick: move |_| step(1), Icon { name: I::Into, size: 20 } }
                Sides { side }
            } else {
                button { class: "st-up", "data-touch": "back-out", aria_label: "Back to the mixer", onclick: move |_| fx.show(None), Icon { name: I::Out, size: 24 } span { "{strip.name}" } }
                Silence { id, muted: strip.muted, soloed: strip.soloed }
            }
        }
    }
}

/// Its Mute, and its Solo if it has one.
#[component]
fn Silence(id: StripId, muted: bool, soloed: Option<bool>) -> Element {
    let touch = use_context::<Touch>();
    let asked = move |edit: Asked| touch.run.call(edit.into());
    rsx! {
        button { class: "st-key m", "data-touch": "mute", aria_label: "Mute", aria_pressed: "{muted}", onclick: move |_| asked(MixerAction::SetMute { id, muted: !muted }.into()), "M" }
        if let Some(soloed) = soloed {
            button { class: "st-key s", "data-touch": "solo", aria_label: "Solo", aria_pressed: "{soloed}", onclick: move |_| asked(solo(id, !soloed)), "S" }
        }
    }
}

/// `effects` in the folders of their phases, in the order they're heard in
/// each. An unclassified effect alone needs no heading. And whether they are
/// heard in the folders' order too.
pub fn by_phase(
    sets: &macro_sets::Sets,
    project: &ProjectState,
    strip: StripId,
    effects: &[FxRow],
) -> (Vec<(Option<&'static str>, Vec<FxRow>)>, bool) {
    let folders = project
        .effects
        .chain(owner(strip))
        .map(|chain| sets.folders(chain))
        .unwrap_or_default();
    let is_one = folders.all.len() < 2;
    let rows = folders.all.iter().map(|folder| {
        let of = effects.iter().filter(|row| folder.blocks.contains(&row.guid));
        (
            (!is_one || folder.phase.is_some()).then(|| macro_page::phase_name(folder.phase)),
            of.cloned().collect::<Vec<_>>(),
        )
    });
    (rows.filter(|(_, rows)| !rows.is_empty()).collect(), folders.is_in_order || is_one)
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
pub(crate) fn StripPage(id: StripId, width: f64, side: Signal<Side>) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let framed = try_use_context::<Frame>().is_some();
    let sets = macro_page::use_sets();
    let shown = use_memo(use_reactive!(|id| {
        let project = touch.project.read();
        let strip = whole(&project, id)?;
        let folders = by_phase(&sets, &project, id, &strip.effects);
        Some((strip, folders))
    }));
    // Taken away, here or by someone else.
    use_effect(move || {
        if shown.read().is_none() && !framed {
            fx.show(None);
        }
    });
    let asked = move |edit: Asked| touch.run.call(edit.into());
    let Some((strip, (folders, is_in_order))) = shown() else {
        return rsx! {};
    };
    let row = width - 24.0;
    let pan = pan();
    let count = strip.effects.len();
    rsx! {
        div { class: "st-in", "data-touch-whole": "{strip.name}",
            Head { id, strip: strip.clone(), side }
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
                if framed {
                    div { class: "st-silence", Silence { id, muted: strip.muted, soloed: strip.soloed } }
                }
                div { class: "st-effects", class: if !strip.effects_on { "st-off" }, "data-touch-effects": "{count}",
                    if count > 0 {
                        AllEffects { of: id, on: strip.effects_on }
                    }
                    if !is_in_order {
                        p { class: "st-order", "Heard in another order than their folders. It stays as it is." }
                    }
                    for (phase, rows) in folders {
                        if let Some(phase) = phase {
                            div { key: "{phase}", class: "st-folder", "data-touch-folder": "{phase}", "{phase}" }
                        }
                        for effect in rows {
                            EffectRow { key: "{effect.slot.0}", effect }
                        }
                    }
                    AddEffect { of: id }
                }
            }
        }
    }
}

/// The host's browser, as context, asked for something to go there: a strip's
/// effects end with a way to add one then, and an effect can be changed for
/// another.
#[derive(Clone, Copy)]
pub struct Browsing(pub Callback<mixer_view_model::placement::Place>);

/// At the end of a strip's effects.
#[component]
pub(crate) fn AddEffect(of: StripId) -> Element {
    let Some(browse) = try_use_context::<Browsing>() else {
        return rsx! {};
    };
    rsx! {
        button { class: "st-add-effect", "data-touch": "add-effect", onclick: move |_| browse.0.call(mixer_view_model::placement::Place::On(owner(of))),
            Icon { name: I::More, size: 18 }
            "Add an effect"
        }
    }
}

/// Others in an effect's place.
#[component]
pub(crate) fn ChangeEffect(block: effect_chains::BlockId) -> Element {
    let Some(browse) = try_use_context::<Browsing>() else {
        return rsx! {};
    };
    rsx! {
        button { class: "st-change-effect", "data-touch": "change-effect", aria_label: "Try others in its place",
            onclick: move |_| browse.0.call(mixer_view_model::placement::Place::Over(block)),
            "Browse"
        }
    }
}

/// An effect to open, and its switch.
#[component]
fn EffectRow(effect: FxRow) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let block = effect.slot;
    let ink = crate::effect::processor_colour(&effect.plugin_name).unwrap_or("#d5d7dc");
    rsx! {
        div { class: "st-effect", style: "--fx-ink:{ink};", class: if !effect.enabled { "off" },
            button { class: "go", "data-touch-effect": "{effect.name}", onclick: move |_| fx.go(FxDepth::Effect { block, from: None }),
                span { class: "n", "{effect.name}" }
                if let Some(why) = &effect.key_problem {
                    small { class: "st-effect-problem", "data-key-problem": "{effect.name}", "Key does nothing: {why}" }
                }
            }
            button { class: "st-power", role: "switch", "data-touch-switch": "{effect.name}", aria_label: "{effect.name}", aria_checked: "{effect.enabled}", onclick: move |_| {
                let edit = inserts::toggle_bypass(&touch.project.peek(), block);
                if let Some(edit) = edit {
                    touch.run.call(edit.into());
                }
            },
                Icon { name: I::Power, size: 18 }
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
pub(crate) fn Switch(on: bool, #[props(default)] waits: bool, name: String, on_press: EventHandler<()>) -> Element {
    rsx! {
        button { class: "st-switch", role: "switch", "data-touch-switch": "{name}", aria_label: "{name}", aria_checked: if waits { "mixed" } else if on { "true" } else { "false" }, onclick: move |_| on_press.call(()), i {} }
    }
}
