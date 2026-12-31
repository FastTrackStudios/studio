//! One effect, all of the page: a row a control, as wide as the phone, the
//! ones reached for first; an EQ's bands as dots on its curve. Which
//! controls an effect has is the host's to say ([`Effects`]).

use std::fmt::Write as _;

use dioxus::prelude::*;
use effect_chains::{BlockId, EffectsAction, Owner};
use mixer::StripId;
use mixer_view_model::inserts;
use parameters::{Normalized, Parameter, Unit};
use project::{ProjectAction, ProjectState};
use signal::{Block, ChainAction, parameter_key};

use crate::Touch;
use crate::frame::{Frame, FxDepth};
use crate::icon::{I, Icon};
use crate::live::{self, Reduction, Spectrum, turns_down};
use crate::mix::{TWICE_MS, use_hold};
use crate::slide::{Slide, Slides};
use crate::strip::{AllEffects, Fx, Switch, whole};

/// What the effects are: the host's, which knows them all.
#[derive(Clone, Copy)]
pub struct Effects {
    /// The controls of a processor (`fts:comp`); none for one it doesn't know.
    pub parameters: fn(&str) -> Vec<Parameter>,
    /// An EQ's curve: dB at each of some frequencies, from its values by id.
    pub response: Response,
}

pub type Response = fn(&dyn Fn(&str, f64) -> f64, &[f64]) -> Vec<f64>;

/// The controls reached for first, by processor, in that order. One not
/// named here shows its first few.
const FIRST: &[(&str, &[&str])] = &[
    (
        "fts:comp",
        &[
            "threshold",
            "ratio",
            "attack",
            "release",
            "makeup",
            "mix",
            "knee",
            "style",
            "automake",
            "autorel",
        ],
    ),
    (
        "fts:gate",
        &["threshold", "reduction", "length", "attack", "hold", "release", "range", "mode"],
    ),
    ("fts:limiter", &["in_gain", "ceiling", "release", "character", "true_peak"]),
    (
        "fts:de-esser",
        &["threshold", "range", "split", "hp", "lp", "mode", "band", "monitor"],
    ),
    ("fts:saturation", &["drive", "mix", "output", "tilt", "profile"]),
    (
        "fts:delay",
        &[
            "time_l",
            "time_r",
            "time_sync",
            "div_l",
            "div_r",
            "feedback",
            "mix",
            "tone",
            "profile",
        ],
    ),
    (
        "fts:reverb",
        &[
            "mix",
            "decay",
            "decay_time",
            "decay_div",
            "size",
            "predelay",
            "pre_div",
            "tone",
            "damping",
            "width",
            "profile",
        ],
    ),
    ("fts:modulation", &["rate", "depth", "mix", "output", "profile"]),
    ("fts:transient", &["attack", "sustain", "attack_time", "sustain_time", "output"]),
];
/// How many of an effect's controls show at first, where [`FIRST`] says none.
const FEW: usize = 10;

/// The controls that do nothing but while another of their effect's is at one
/// of its places: a time is a part of the most there is, or in seconds, or a
/// note, and only one of them is heard. (Processor, control, the other, its
/// place.)
const ONLY_WHILE: &[(&str, &str, &str, usize)] = &[
    ("fts:reverb", "decay", "decay_mode", 0),
    ("fts:reverb", "decay_time", "decay_mode", 1),
    ("fts:reverb", "decay_div", "decay_mode", 2),
    ("fts:reverb", "predelay", "pre_sync", 0),
    ("fts:reverb", "pre_div", "pre_sync", 1),
    ("fts:delay", "time_l", "time_sync", 0),
    ("fts:delay", "time_r", "time_sync", 0),
    ("fts:delay", "div_l", "time_sync", 1),
    ("fts:delay", "div_r", "time_sync", 1),
];

/// Each kind of effect's colour; an EQ's is its bands' ([`pitch_colour`]).
/// One not named here has the app's.
const COLOURS: &[(&str, &str)] = &[
    (EQ, "#8f959e"),
    ("fts:comp", "#e0b23a"),
    ("fts:gate", "#e0b23a"),
    ("fts:limiter", "#e0b23a"),
    ("fts:master-limiter", "#e0b23a"),
    ("fts:transient", "#e0b23a"),
    ("fts:de-esser", "#e0b23a"),
    ("fts:saturation", "#dc4338"),
    ("fts:delay", "#3f8cf0"),
    ("fts:reverb", "#9a70ee"),
    ("fts:modulation", "#36bfd2"),
];

/// A frequency's colour: low warm, high cool, as the EQ's own window has it.
fn pitch_colour(hz: f64) -> String {
    let t = ((hz / 40.0).ln() / (14_000.0_f64 / 40.0).ln()).clamp(0.0, 1.0);
    format!(
        "oklch(0.79 {:.3} {:.1})",
        0.125 + 0.02 * (t * 3.1).sin(),
        44.0 + 246.0 * t.powf(1.05)
    )
}

const EQ: &str = "fts:eq";
/// The EQ's hardware models' controls start so, by its `model`.
const MODELS: [&str; 6] = ["", "pultec_", "neve_", "api_", "ssl_", "ssl_"];
/// The shapes that have a gain, by number (`eq::SHAPES`): bell, shelves, tilts.
const WITH_GAIN: [usize; 6] = [0, 1, 2, 7, 8, 10];
/// The cuts, which have a slope.
const CUTS: [usize; 2] = [3, 4];
/// A dot is taken from this far, px: a thumb is wide.
const REACH: f64 = 40.0;
/// The curve's height, px.
const TALL: f64 = 214.0;
/// From this width on, the picture has the controls beside it: a phone on its
/// side has no room for them under it.
const BESIDE: f64 = 660.0;
/// The pictures' colours: a stylesheet's don't reach into one in the phone app.
pub(crate) const INK: &str = "#edf0f4";
pub(crate) const GRID: &str = "#272e38";
/// The curve's points.
const POINTS: usize = 120;

/// An effect's block, and its controls.
#[derive(Debug, Clone, PartialEq)]
pub struct Shown {
    pub owner: Owner,
    pub layer: String,
    pub block: Block,
    pub parameters: Vec<Parameter>,
}

pub(crate) fn processor_colour(processor: &str) -> Option<&'static str> {
    COLOURS.iter().find(|(id, _)| *id == processor).map(|(_, colour)| *colour)
}

impl Shown {
    pub fn of(project: &ProjectState, id: BlockId, parameters: impl Fn(&str) -> Vec<Parameter>) -> Option<Shown> {
        let (owner, layer, block) = project.effects.block(id.0)?;
        Some(Shown {
            owner,
            layer: layer.to_owned(),
            parameters: parameters(&block.kind.processor().to_string()),
            block: block.clone(),
        })
    }

    fn is_eq(&self) -> bool {
        self.block.kind.processor().to_string() == EQ
    }

    /// Its kind's colour, if it has one.
    pub(crate) fn colour(&self) -> Option<&'static str> {
        processor_colour(&self.block.kind.processor().to_string())
    }

    /// Control `key`'s own colour: a band's.
    pub(crate) fn colour_of(&self, key: &str) -> Option<String> {
        let (_, n) = key.rsplit_once('_').filter(|_| self.is_eq())?;
        let hz = self.control(&format!("freq_{}", n.parse::<usize>().ok()?))?.default;
        Some(pitch_colour(self.value(&format!("freq_{n}"), hz)))
    }

    pub fn control(&self, key: &str) -> Option<&Parameter> {
        self.place(key).map(|at| &self.parameters[at])
    }

    /// Where control `key` is in its processor's list.
    fn place(&self, key: &str) -> Option<usize> {
        self.parameters.iter().position(|parameter| parameter_key(&parameter.id) == key)
    }

    /// Control `key`'s value now; `fallback` for one it hasn't.
    pub fn value(&self, key: &str, fallback: f64) -> f64 {
        let Some(at) = self.place(key) else {
            return self.block.params.get(key).copied().unwrap_or(fallback);
        };
        self.block.held(&self.parameters, at).unwrap_or(self.parameters[at].default)
    }

    pub(crate) fn act(&self, action: ChainAction) -> ProjectAction {
        ProjectAction::Effects(EffectsAction { owner: self.owner, action })
    }

    /// Control `key` set to `value`, in its own units.
    pub fn set(&self, key: &str, value: f64) -> ProjectAction {
        self.act(ChainAction::SetBlockParameter {
            layer: self.layer.clone(),
            block: self.block.id.clone(),
            parameter: key.to_owned(),
            value,
        })
    }

    /// Control `key` put back to where it starts, if it isn't there. One that
    /// is known is set to that, not let go of: an older song's value under its
    /// place would show through, and a macro would take it for untouched.
    pub fn reset(&self, key: &str) -> Option<ProjectAction> {
        if let Some(control) = self.control(key) {
            return (self.value(key, control.default) != control.default).then(|| self.set(key, control.default));
        }
        self.block.params.contains_key(key).then(|| {
            self.act(ChainAction::ResetBlockParameter {
                layer: self.layer.clone(),
                block: self.block.id.clone(),
                parameter: key.to_owned(),
            })
        })
    }

    /// The keys of the controls shown at first, and of the others. `band`:
    /// the EQ's, whose controls come first.
    pub fn keys(&self, band: Option<usize>) -> (Vec<String>, Vec<String>) {
        let all: Vec<String> = self.parameters.iter().map(|parameter| parameter_key(&parameter.id)).collect();
        let first: Vec<String> = if self.is_eq() {
            self.eq_keys(band)
        } else {
            let processor = self.block.kind.processor().to_string();
            match FIRST.iter().find(|(id, _)| *id == processor) {
                Some((_, keys)) => keys.iter().map(|key| (*key).to_owned()).collect(),
                None if all.len() <= FEW + 2 => all.clone(),
                None => all.iter().take(FEW).cloned().collect(),
            }
        };
        let others = all.iter().filter(|key| !first.contains(key) && self.is_shown(key, band));
        let others = others.cloned().collect();
        let first = first.into_iter().filter(|key| all.contains(key) && self.is_heard(key));
        (first.collect(), others)
    }

    /// Whether the control does anything as the effect is set: not another
    /// model's, another band's, or a band's of a compressor that has one.
    fn is_shown(&self, key: &str, band: Option<usize>) -> bool {
        if self.is_eq() {
            let models = MODELS.iter().skip(1).any(|model| key.starts_with(model));
            let of = key.rsplit_once('_').and_then(|(_, n)| n.parse::<usize>().ok());
            return !models && of.is_none_or(|of| Some(of) == band) && !key.starts_with("analyzer_");
        }
        self.is_heard(key) && (!(key.starts_with("mb_") || key.starts_with("split_")) || self.value("bands", 0.0) >= 0.5)
    }

    /// Whether what control `key` needs is as it needs it ([`ONLY_WHILE`]).
    fn is_heard(&self, key: &str) -> bool {
        let processor = self.block.kind.processor().to_string();
        let mut needs = ONLY_WHILE.iter().filter(|(of, control, ..)| *of == processor && *control == key);
        needs.all(|(_, _, other, place)| self.value(other, 0.0).round() as usize == *place)
    }

    fn model(&self) -> usize {
        self.value("model", 0.0).round() as usize
    }

    fn eq_keys(&self, band: Option<usize>) -> Vec<String> {
        let model = MODELS.get(self.model()).copied().unwrap_or_default();
        let mut keys = Vec::new();
        if model.is_empty() {
            if let Some(n) = band {
                let shape = self.value(&format!("type_{n}"), 0.0).round() as usize;
                keys.push(format!("freq_{n}"));
                if WITH_GAIN.contains(&shape) {
                    keys.push(format!("gain_{n}"));
                }
                keys.push(format!("q_{n}"));
                if CUTS.contains(&shape) {
                    keys.push(format!("slope_{n}"));
                }
                keys.push(format!("type_{n}"));
            }
        } else {
            let own = self.parameters.iter().map(|parameter| parameter_key(&parameter.id));
            keys.extend(own.filter(|key| key.starts_with(model)));
        }
        keys.extend(["output_gain", "model"].map(str::to_owned));
        keys
    }

    /// The EQ's bands that are on.
    pub fn bands(&self) -> Vec<Band> {
        (1..)
            .take_while(|n| self.control(&format!("on_{n}")).is_some())
            .filter(|n| self.value(&format!("on_{n}"), 0.0) >= 0.5)
            .map(|n| {
                let shape = self.value(&format!("type_{n}"), 0.0).round() as usize;
                let gain = self.value(&format!("gain_{n}"), 0.0);
                Band {
                    n,
                    hz: self.value(&format!("freq_{n}"), 1_000.0),
                    gain: WITH_GAIN.contains(&shape).then_some(gain),
                }
            })
            .collect()
    }

    /// What puts a new bell on the EQ, and its number; none once all are on.
    pub fn new_band(&self) -> Option<(usize, Vec<ProjectAction>)> {
        let n = (1..)
            .take_while(|n| self.control(&format!("on_{n}")).is_some())
            .find(|n| self.value(&format!("on_{n}"), 0.0) < 0.5)?;
        let set = [("type", 0.0), ("freq", 1_000.0), ("gain", 0.0), ("q", 1.0), ("on", 1.0)];
        Some((
            n,
            set.iter().map(|(what, value)| self.set(&format!("{what}_{n}"), *value)).collect(),
        ))
    }
}

/// One of an EQ's bands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Band {
    /// From 1.
    pub n: usize,
    pub hz: f64,
    /// None for a shape without one (a cut).
    pub gain: Option<f64>,
}

/// The curve's page: 20 Hz to 20 kHz across, `room` dB either way of the middle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Graph {
    pub width: f64,
    pub room: f64,
}

impl Graph {
    pub fn x(self, hz: f64) -> f64 {
        (hz.max(1.0) / 20.0).ln() / 1_000f64.ln() * self.width
    }

    pub fn y(self, db: f64) -> f64 {
        (0.5 - db / (2.0 * self.room)) * TALL
    }

    pub fn hz(self, x: f64) -> f64 {
        20.0 * 1_000f64.powf((x / self.width).clamp(0.0, 1.0))
    }

    pub fn db(self, y: f64) -> f64 {
        ((0.5 - y / TALL) * 2.0 * self.room).clamp(-self.room, self.room)
    }

    fn dot(self, band: Band) -> (f64, f64) {
        (self.x(band.hz), self.y(band.gain.unwrap_or(0.0)).clamp(0.0, TALL))
    }

    /// The band a thumb at `x`, `y` takes: the nearest within its reach.
    pub fn at(self, bands: &[Band], x: f64, y: f64) -> Option<Band> {
        let far = |band: &Band| {
            let (across, down) = self.dot(*band);
            (across - x).hypot(down - y)
        };
        let near = bands.iter().copied().filter(|band| far(band) <= REACH);
        near.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The curve through `levels`, dB, evenly across.
    fn path(self, levels: &[f64]) -> String {
        let mut path = String::with_capacity(levels.len() * 14);
        let step = self.width / (levels.len().max(2) - 1) as f64;
        for (n, db) in levels.iter().enumerate() {
            let to = if n == 0 { 'M' } else { 'L' };
            let y = self.y(*db).clamp(-4.0, TALL + 4.0);
            write!(path, "{to}{:.1} {y:.1}", n as f64 * step).expect("a string takes it");
        }
        path
    }
}

/// The host's editor of a whole rig (patches of effects, in one insert), lent
/// as a context: there's one place a rig is edited, and it's not these pages.
#[derive(Clone, Copy)]
pub struct RigEditor {
    /// Whether this insert is a rig it opens.
    pub opens: fn(&ProjectState, BlockId) -> bool,
    pub open: Callback<BlockId>,
}

#[component]
pub(crate) fn EffectPage(strip: StripId, id: BlockId, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let fx = use_context::<Fx>();
    let framed = try_use_context::<Frame>().is_some();
    let editor = try_use_context::<RigEditor>();
    let shown = use_memo(use_reactive!(|id| Shown::of(&touch.project.read(), id, touch.effects.parameters)));
    let facts = use_memo(use_reactive!(|(strip, id)| {
        let strip = whole(&touch.project.read(), strip)?;
        let row = strip.effects.iter().find(|row| row.slot == id)?;
        Some((strip.name.clone(), row.name.clone(), row.enabled, strip.effects_on))
    }));
    let mut band = use_signal(|| None::<usize>);
    let mut all = use_signal(|| false);
    // Taken off, here or by someone else.
    use_effect(move || {
        if shown.read().is_none() || facts.read().is_none() {
            fx.go(FxDepth::All);
        }
    });
    // The band looked at: the one chosen, else the first there is.
    let on = use_memo(move || {
        let shown = shown.read();
        let bands = shown.as_ref().filter(|shown| shown.is_eq()).map(Shown::bands).unwrap_or_default();
        let chosen = band().filter(|n| bands.iter().any(|band| band.n == *n));
        chosen.or_else(|| bands.first().map(|band| band.n))
    });
    // Its name alone: how far away it is changes every moment.
    let away = use_memo(move || {
        touch
            .far
            .read()
            .as_ref()
            .map_or_else(|| "a computer".to_owned(), |far| far.name.clone())
    });
    let run = move |action: ProjectAction| touch.run.call(action.into());
    let drawn = crate::face::use_has_face(shown.read().as_ref());
    let Some((effect, (whose, name, enabled, together))) = shown().zip(facts()) else {
        return rsx! {};
    };
    if effect.block.kind.processor().to_string() == "fts:layers" {
        let session = ::face::PanelSession {
            slot: id.0.to_string(),
            state: effect.block.state.clone(),
            apply: EventHandler::new(move |(_, state): ::face::PanelChange| {
                run(effect.act(ChainAction::SetBlockState {
                    layer: effect.layer.clone(),
                    block: effect.block.id.clone(),
                    state,
                }));
            }),
        };
        return rsx! {
            div { class: "st-in", "data-touch-effect-page": "{name}",
                sound_layers_view::Kit { key: "{id.0}", session, phone: true }
            }
        };
    }
    let editor = editor.filter(|editor| (editor.opens)(&touch.project.peek(), id));
    if drawn != Some(false) && editor.is_none() {
        let back = rsx! {
            button { class: "st-out", "data-touch": "back-out", aria_label: "Back to {whose}", onclick: move |_| fx.go(FxDepth::All), Icon { name: I::Out, size: 24 } }
        };
        return rsx! {
            div { class: "st-in", "data-touch-effect-page": "{name}",
                if !together {
                    AllEffects { of: strip, on: false }
                }
                div { class: "st-face", crate::face::BlockFace { id, before: Some(rsx! { if !framed { {back} } crate::strip::ChangeEffect { block: id } }) } }
            }
        };
    }
    let colour = effect.colour();
    let curve = effect.is_eq() && effect.model() == 0;
    let turns_down = touch.live.is_some() && turns_down(&effect).is_some();
    let beside = (curve || turns_down) && width >= BESIDE;
    let row = if beside { width / 2.0 } else { width } - 24.0;
    let (first, others) = effect.keys(on());
    rsx! {
        div { class: "st-in", class: if colour.is_some() { "st-tint" }, style: "--fx:{colour.unwrap_or_default()}", "data-touch-effect-page": "{name}",
            div { class: "st-in-head",
                button { class: "st-up", class: if framed { "framed" }, "data-touch": "back-out", aria_label: "Back to {whose}", onclick: move |_| fx.go(FxDepth::All),
                    if !framed { Icon { name: I::Out, size: 24 } }
                    span { "{name}" }
                    span { class: "of", "{whose}" }
                }
                crate::strip::ChangeEffect { block: id }
                Switch { on: enabled, name: "On", on_press: move |()| {
                    let edit = inserts::toggle_bypass(&touch.project.peek(), id);
                    if let Some(edit) = edit {
                        touch.run.call(edit.into());
                    }
                } }
            }
            div { class: "st-scroll", class: if !(enabled && together) { "st-off" }, class: if beside { "st-beside" },
                if !together {
                    AllEffects { of: strip, on: false }
                }
                if let Some(editor) = editor {
                    button { class: "st-more", "data-touch": "rig-editor", onclick: move |_| editor.open.call(id), "Edit the rig" }
                } else if effect.parameters.is_empty() {
                    p { class: "st-none", "Its controls open on {away}" }
                }
                if curve {
                    Curve { effect: effect.clone(), id, band: on(), width: row, on_band: move |n| band.set(Some(n)) }
                    Bands { effect: effect.clone(), band: on(), on_band: move |n| band.set(Some(n)) }
                }
                if turns_down {
                    Reduction { effect: effect.clone(), id, width: row, tall: if beside { TALL } else { live::TALL } }
                }
                Slides {
                    on_slide: move |(key, at): (String, f64)| {
                        let action = shown.peek().as_ref().and_then(|shown| {
                            let to = shown.control(&key)?.plain(Normalized::new(at));
                            // One of a few places: said once it's another.
                            (shown.value(&key, f64::NAN) != to).then(|| shown.set(&key, to))
                        });
                        if let Some(action) = action {
                            run(action);
                        }
                    },
                    on_reset: move |key: String| {
                        let action = shown.peek().as_ref().and_then(|shown| shown.reset(&key));
                        if let Some(action) = action {
                            run(action);
                        }
                    },
                    for key in first.into_iter().chain(if all() { others.clone() } else { Vec::new() }) {
                        Control { key: "{key}", effect: effect.clone(), of: key.clone(), width: row }
                    }
                }
                if !others.is_empty() {
                    button { class: "st-more", "data-touch": "all-controls", aria_expanded: "{all}", onclick: move |_| all.toggle(), if all() { "Fewer controls" } else { "All controls" } }
                }
            }
        }
    }
}

/// What `effect` shows of itself, `width` logical px wide: an EQ's curve,
/// its dots to move and `band` marked, or how far it turns the sound down.
/// `None` for one that has no picture.
pub(crate) fn picture_of(touch: Touch, effect: Shown, id: BlockId, band: Option<usize>, width: f64) -> Option<Element> {
    let width = width - 24.0;
    if effect.is_eq() && effect.model() == 0 {
        return Some(rsx! { Curve { effect, id, band, width, on_band: move |_| {} } });
    }
    let turns_down = touch.live.is_some() && turns_down(&effect).is_some();
    turns_down.then(|| rsx! { Reduction { effect, id, width, tall: TALL } })
}

/// The control's own name, without its band's (`B3 Freq`): the page says that.
fn called(name: &str) -> &str {
    match name.split_once(' ') {
        Some((band, rest)) if band.len() > 1 && band.starts_with('B') && band[1..].bytes().all(|b| b.is_ascii_digit()) => rest,
        _ => name,
    }
}

/// A control's row: a slider, a switch, or its choices.
#[component]
fn Control(effect: Shown, of: String, width: f64) -> Element {
    let touch = use_context::<Touch>();
    let mut open = use_signal(|| false);
    let Some(parameter) = effect.control(&of).cloned() else {
        return rsx! {};
    };
    let value = effect.value(&of, parameter.default);
    let name = called(&parameter.name).to_owned();
    match &parameter.unit {
        Unit::Toggle => {
            let on = value >= 0.5;
            rsx! {
                div { class: "st-pick", span { class: "n", "{name}" }
                    Switch { on, name: "{of}", on_press: move |()| touch.run.call(effect.set(&of, if on { 0.0 } else { 1.0 }).into()) }
                }
            }
        }
        Unit::Choice(names) => {
            let now = value.round() as usize;
            rsx! {
                button { class: "st-pick", "data-touch-choice": "{of}", aria_expanded: "{open}", onclick: move |_| open.toggle(),
                    span { class: "n", "{name}" }
                    span { class: "db", "{parameter.text(value)}" }
                    span { class: if open() { "turn open" } else { "turn" }, Icon { name: I::Into, size: 18 } }
                }
                if open() {
                    div { class: "st-choices",
                        for (n, choice) in names.iter().enumerate() {
                            button {
                                key: "{n}",
                                "data-touch-chosen": "{choice}",
                                aria_pressed: "{n == now}",
                                onclick: {
                                    let (effect, of) = (effect.clone(), of.clone());
                                    move |_| {
                                        open.set(false);
                                        touch.run.call(effect.set(&of, n as f64).into());
                                    }
                                },
                                "{choice}"
                            }
                        }
                    }
                }
            }
        }
        _ => rsx! {
            Slide {
                colour: effect.colour_of(&of),
                id: of,
                name,
                text: parameter.text(value),
                at: parameter.normalize(value).get(),
                centre: (parameter.min < 0.0 && parameter.max > 0.0).then(|| parameter.normalize(0.0).get()),
                width,
            }
        },
    }
}

/// A finger on a dot.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Grab {
    pointer: i32,
    band: Band,
    /// Where it came down in the window, and the dot's place then.
    down: (f64, f64),
    dot: (f64, f64),
    /// The page's scale stands while it's held.
    graph: Graph,
    moving: bool,
}

/// The EQ's curve, its bands dots to move.
#[component]
fn Curve(effect: Shown, id: BlockId, band: Option<usize>, width: f64, on_band: EventHandler<usize>) -> Element {
    let touch = use_context::<Touch>();
    let mut grab = use_signal(|| None::<Grab>);
    let mut tapped = use_signal(|| None::<(f64, usize)>);
    let bands = effect.bands();
    let loudest = bands
        .iter()
        .filter_map(|band| band.gain)
        .fold(0.0_f64, |most, gain| most.max(gain.abs()));
    let graph = grab().map_or(
        Graph {
            width,
            room: if loudest > 14.0 { 30.0 } else { 15.0 },
        },
        |grab| grab.graph,
    );
    let hz: Vec<f64> = (0..POINTS).map(|n| graph.hz(width * n as f64 / (POINTS - 1) as f64)).collect();
    let levels = (touch.effects.response)(&|key, fallback| effect.value(key, fallback), &hz);
    let line = graph.path(&levels);
    let middle = TALL / 2.0;
    let run = move |action: ProjectAction| touch.run.call(action.into());
    let hold = use_hold();
    let mut let_go = move |event: &PointerEvent| {
        // Another finger's: this one is still on it.
        if grab.peek().is_none_or(|now| now.pointer != event.pointer_id()) {
            return None;
        }
        hold.ends();
        grab.write().take()
    };
    let at_dot = bands.clone();
    let moved = effect.clone();
    let lifted = effect.clone();
    rsx! {
        div {
            class: "st-curve",
            "data-touch-curve": "{bands.len()}",
            style: "height:{TALL}px;",
            onpointerdown: move |event| {
                if grab.peek().is_some() {
                    return;
                }
                let (here, down) = (event.element_coordinates(), event.client_coordinates());
                if let Some(band) = graph.at(&at_dot, here.x, here.y) {
                    on_band.call(band.n);
                    grab.set(Some(Grab { pointer: event.pointer_id(), band, down: (down.x, down.y), dot: graph.dot(band), graph, moving: false }));
                }
            },
            onpointermove: move |event| {
                let Some(mut now) = *grab.peek() else { return };
                if now.pointer != event.pointer_id() {
                    return;
                }
                let at = event.client_coordinates();
                let (x, y) = (at.x - now.down.0, at.y - now.down.1);
                if !now.moving {
                    if x.hypot(y) < 6.0 {
                        return;
                    }
                    now.moving = true;
                    grab.set(Some(now));
                    tapped.set(None);
                    hold.begins();
                }
                let n = now.band.n;
                run(moved.set(&format!("freq_{n}"), graph.hz(now.dot.0 + x)));
                if now.band.gain.is_some() {
                    run(moved.set(&format!("gain_{n}"), graph.db(now.dot.1 + y)));
                }
            },
            onpointerup: move |event| {
                let Some(was) = let_go(&event).filter(|was| !was.moving) else { return };
                let (at, n) = ((touch.now_ms)(), was.band.n);
                let twice = tapped.peek().is_some_and(|(then, on)| on == n && at - then < TWICE_MS);
                tapped.set((!twice).then_some((at, n)));
                if twice && let Some(action) = lifted.reset(&format!("gain_{n}")) {
                    run(action);
                }
            },
            onpointercancel: move |event| { let_go(&event); },
            Spectrum { id, width, tall: TALL }
            svg { width: "{width}", height: "{TALL}", view_box: "0 0 {width} {TALL}",
                for hz in [100.0, 1_000.0, 10_000.0] {
                    line { key: "{hz}", x1: "{graph.x(hz)}", x2: "{graph.x(hz)}", y1: "0", y2: "{TALL}", stroke: GRID }
                }
                line { x1: "0", x2: "{width}", y1: "{middle}", y2: "{middle}", stroke: GRID }
                path { d: "{line}L{width} {middle}L0 {middle}Z", fill: INK, fill_opacity: "0.1" }
                path { d: "{line}", fill: "none", stroke: INK, stroke_width: "3" }
            }
            for (hz, says) in [(100.0, "100"), (1_000.0, "1k"), (10_000.0, "10k")] {
                span { key: "t{hz}", class: "hz num", style: "left:{graph.x(hz) + 5.0}px", "{says}" }
            }
            for each in bands.iter().copied() {
                i { key: "{each.n}", class: "num", class: if band == Some(each.n) { "on" }, "data-touch-dot": "{each.n}", style: "--b:{pitch_colour(each.hz)}; left:{graph.dot(each).0}px; top:{graph.dot(each).1}px;", "{each.n}" }
            }
        }
    }
}

/// Its bands by number, another one, and the one looked at taken off.
#[component]
fn Bands(effect: Shown, band: Option<usize>, on_band: EventHandler<usize>) -> Element {
    let touch = use_context::<Touch>();
    let bands = effect.bands();
    let gone = effect.clone();
    let run = move |action: ProjectAction| touch.run.call(action.into());
    rsx! {
        div { class: "st-bands",
            for each in bands.iter().copied() {
                button { key: "{each.n}", class: "num", "data-touch-band": "{each.n}", style: "--b:{pitch_colour(each.hz)}", aria_pressed: "{band == Some(each.n)}", onclick: move |_| on_band.call(each.n), "{each.n}" }
            }
            button { "data-touch": "new-band", aria_label: "Another band",
                onclick: {
                    let effect = effect.clone();
                    move |_| {
                        let Some((n, actions)) = effect.new_band() else { return };
                        // One step back.
                        touch.held.call(true);
                        actions.into_iter().for_each(run);
                        touch.held.call(false);
                        on_band.call(n);
                    }
                },
                Icon { name: I::More, size: 22 }
            }
            if let Some(n) = band {
                button { class: "away", "data-touch": "band-away", aria_label: "Take band {n} off", onclick: move |_| run(gone.set(&format!("on_{n}"), 0.0)), Icon { name: I::Close, size: 20 } }
            }
        }
    }
}
