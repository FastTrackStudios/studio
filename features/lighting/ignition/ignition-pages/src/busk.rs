//! Live: busking the lights. The look and its colour, the focus, Back, GO
//! and Auto, the energy, the tempo, the six actions, the holds; and More:
//! the masters, the song's cues and the auto mode. What each press does is
//! `launcher_model::console`'s, pressed on the shared busk.
//!
//! An action plays while it's held. Slid up past the mark it locks and
//! goes on with the finger off (`launcher_model::gesture`); its key opens
//! its controls, where Latch keeps every press of it on.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, Change, Crossfade, Focus, Hold, Master, SongCues, TimeScale, View};
use launcher_model::console::{
    self as model, Action, BADGE_HOLD_MS, BARS, CRASH, Controls, DROPS, FADES, HOLD_MS, METERS, MasterFader, RESET_MS, SETTLES, Steps,
    badge, badge_held, beat_in_bar, go_words, hold_colour, hold_word, masters_warning, meter_of, ring_beats, ring_of, stepped, tag_of,
};
use launcher_model::desk::{ActionChoices, PhoneDesk};
use launcher_model::gesture::{Gesture, Release};
use launcher_model::live_fx::{FxItem, FxKind, LightAsk, Tagged};
use launcher_model::navigation::Tab;
use launcher_view::{I, Icon, now_ms, use_busk, use_send};

use crate::parts::{Fader, Grab, Guarded, Held, Say, Seg};

/// What the page keeps of its own: the open action, what's latched, locked
/// and picked by hand, the settings the busk doesn't keep, More open.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Ui {
    panel: Option<Action>,
    latch: Vec<Action>,
    /// Going on with the finger off: slid up and let go.
    locked: Vec<Action>,
    pins: BTreeMap<usize, FxItem>,
    controls: Controls,
    leads: bool,
    /// The masters, over the page.
    pub more: bool,
}

/// The ending's crash, on.
const CRASH_ON: &str = "On";

impl Ui {
    /// An action's controls are open, over the page.
    #[must_use]
    pub fn controls_open(&self) -> bool {
        self.panel.is_some() && !self.more
    }
}

/// An action's place in [`Action::ALL`].
fn slot(action: Action) -> usize {
    Action::ALL.iter().position(|each| *each == action).unwrap_or(0)
}

/// What's shown: in Live the room, else the room with what waits.
fn shown_energy(busk: &Busk) -> f32 {
    if busk.view == View::Live {
        busk.energy
    } else {
        busk.pending.energy.unwrap_or(busk.energy)
    }
}

fn shown_focus(busk: &Busk) -> Focus {
    Focus::nearest(if busk.view == View::Live {
        busk.focus
    } else {
        busk.pending.focus.unwrap_or(busk.focus)
    })
}

/// The energy steps of the look playing, else the desk's levels.
fn steps_of(desk: &PhoneDesk, busk: &Busk) -> Steps {
    Steps(match busk.look.as_deref().and_then(|name| desk.look_named(name)) {
        Some(look) if !look.steps.is_empty() => look.steps.iter().map(|step| (step.name.clone(), step.at)).collect(),
        _ => launcher_model::looks::evenly(&desk.levels())
            .into_iter()
            .map(|step| (step.name, step.at))
            .collect(),
    })
}

/// What each action can play at the look and energy now, and plays next.
#[derive(Debug, Clone, PartialEq, Default)]
struct Offers {
    choices: Vec<ActionChoices>,
    next: Vec<Option<Tagged>>,
    /// The ending's crash.
    crash: Option<Tagged>,
    hits: Vec<Tagged>,
}

impl Offers {
    fn of(desk: &PhoneDesk, busk: &Busk, pins: &BTreeMap<usize, FxItem>, at: f64) -> Offers {
        let choices: Vec<ActionChoices> = Action::ALL
            .iter()
            .map(|action| match action.kind() {
                Some(FxKind::Swell) => {
                    let swells = desk.action_choices(FxKind::Swell, busk.look.as_deref(), busk.energy);
                    if swells.choices.is_empty() {
                        desk.action_choices(FxKind::Final, busk.look.as_deref(), busk.energy)
                    } else {
                        swells
                    }
                }
                Some(kind) => desk.action_choices(kind, busk.look.as_deref(), busk.energy),
                // Stop Groove freezes what plays: always the generic one's.
                None => desk
                    .generic_action("stop-groove")
                    .map(|(source, generic)| ActionChoices {
                        choices: Vec::new(),
                        source: Some(source),
                        name: generic.name.clone(),
                    })
                    .unwrap_or_default(),
            })
            .collect();
        let next = Action::ALL
            .iter()
            .enumerate()
            .map(|(n, action)| {
                action.kind().and_then(|kind| {
                    model::next_of(
                        busk,
                        &choices[n].choices,
                        pins.get(&n),
                        if kind == FxKind::Swell { FxKind::Build } else { kind },
                        at,
                    )
                })
            })
            .collect();
        let finals = desk.choices_at(FxKind::Final, busk.look.as_deref(), busk.energy);
        let finals = if finals.is_empty() { choices[0].choices.clone() } else { finals };
        let crash = launcher_model::live_fx::next_fx(busk, FxKind::Final, &finals, at);
        Offers {
            next,
            crash,
            hits: desk.choices(FxKind::Hit, busk.look.as_deref()),
            choices,
        }
    }

    /// The name `action`'s pad shows under it.
    fn under(&self, action: Action, busk: &Busk) -> Option<String> {
        let n = slot(action);
        let running = action.running(busk);
        let next = || self.next.get(n)?.as_ref().map(|each| each.item.name().to_owned());
        match action {
            Action::Groove => Some(format!("{} beats", busk.groove_beats)),
            Action::Hit if busk.view == View::Blind => busk.audition.as_ref().map(|item| item.name().to_owned()).or_else(next),
            _ if running => action.playing(busk),
            _ => next(),
        }
    }
}

/// The page's own: everything its parts share.
#[derive(Clone, Copy, PartialEq)]
struct Here {
    desk: ReadSignal<PhoneDesk>,
    busk: Signal<Busk>,
    ui: Signal<Ui>,
    offers: Memo<Offers>,
    send: Callback<BuskPress>,
    ask: Callback<LightAsk>,
}

impl Here {
    fn change(self, change: Change) {
        self.send.call(BuskPress::Change { change, at: now_ms() });
    }

    fn all(self, presses: Vec<BuskPress>) {
        for press in presses {
            self.send.call(press);
        }
    }

    /// `action` begun: false when it has nothing to play.
    fn start(self, action: Action) -> bool {
        let busk = self.busk.peek().clone();
        let offers = self.offers.peek().clone();
        let controls = self.ui.peek().controls.clone();
        let out = model::fire(
            action,
            &busk,
            offers.next[slot(action)].clone(),
            &controls,
            offers.crash.clone(),
            &offers.choices[0].choices,
            now_ms(),
        );
        let plays = !out.is_empty();
        self.all(out);
        plays
    }

    fn stop(self, action: Action) {
        let busk = self.busk.peek().clone();
        let controls = self.ui.peek().controls.clone();
        let crash = self.offers.peek().crash.clone();
        self.all(model::release(action, &busk, &controls, crash, now_ms()));
    }
}

/// The page. `ui` is kept by the app's page picker, so a latch or a pick
/// outlasts a look at another page.
#[component]
pub fn BuskPage(desk: ReadSignal<PhoneDesk>, on_light: Callback<LightAsk>, ui: Signal<Ui>) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    let pins = use_memo(move || ui.read().pins.clone());
    let offers = use_memo(move || Offers::of(&desk.read(), &busk.read(), &pins.read(), now_ms()));
    let here = Here {
        desk,
        busk,
        ui,
        offers,
        send,
        ask: on_light,
    };
    let view = use_memo(move || busk.read().view);
    let auto = use_memo(move || busk.read().auto);
    let more = use_memo(move || ui.read().more);
    // A phone on its side: what's chosen on the left, what's hit on the right.
    let shell = crate::shell::use_shell();
    let side = use_memo(move || crate::shell::on_its_side((shell.size)()));
    let main = rsx! {
        div { class: "gn-main",
            Energy { here }
            div { class: "gn-side",
                Tempo { here }
                Pads { here }
            }
        }
    };
    let class = format!("gn-busk v-{}{}", view().name().to_lowercase(), if auto() { " auto" } else { "" });
    rsx! {
        div { class, "data-console": "", "data-console-view": "{view().name()}",
            if more() {
                More { here }
            } else if side() {
                div { class: "gn-cols",
                    div { class: "gn-chosen",
                        Panel { here }
                        if !ui.read().controls_open() {
                            Look { here }
                            FocusRow { here }
                        }
                        Go { here }
                        Holds { here }
                    }
                    {main}
                }
            } else {
                Panel { here }
                if !ui.read().controls_open() {
                    Points { here }
                }
                Look { here }
                FocusRow { here }
                Go { here }
                {main}
                Holds { here }
            }
        }
    }
}

/// Something you took from the auto mode.
#[component]
fn Yours(on: bool) -> Element {
    rsx! {
        if on { span { class: "gn-yours", "YOU" } }
    }
}

/// The look, its colour preset, and when a press lands.
#[component]
fn Look(here: Here) -> Element {
    let now = here.busk.read();
    let desk = here.desk.read();
    let look = now.pending.look.clone().unwrap_or(now.look.clone());
    let preset = desk.presets.get(now.pending.preset.unwrap_or(now.preset)).cloned();
    let colours: Vec<String> = preset
        .as_ref()
        .map(|preset| preset.colours.iter().take(4).map(|(_, css)| css.clone()).collect())
        .unwrap_or_default();
    let name = look.clone().unwrap_or_else(|| "No look".to_owned());
    rsx! {
        div { class: "gn-row look",
            button { class: "gn-cell look", "data-console-press": "look", "data-console-look": "{name}", "data-waits": now.pending.look.is_some(), onclick: move |_| here.ask.call(LightAsk::Open(Tab::Looks)),
                span { class: "gn-k", "Look" Yours { on: now.taken.look } }
                b { class: if look.is_none() { "none" } else { "" }, "{name}" }
            }
            button { class: "gn-cell colour", "data-console-press": "colour", "data-waits": now.pending.preset.is_some() || now.pending.next_colours > 0, onclick: move |_| here.ask.call(LightAsk::Open(Tab::LightColours)),
                span { class: "gn-swatches",
                    for (n , css) in colours.into_iter().enumerate() {
                        span { key: "{n}", style: "background:{css};" }
                    }
                }
                b { class: if preset.is_none() { "none" } else { "" }, {preset.as_ref().map_or("No colour", |preset| preset.name.as_str())} }
            }
            ViewKey { send: here.send }
        }
    }
}

/// Live · Queued · Blind: held, it moves on.
#[component]
fn ViewKey(send: Callback<BuskPress>) -> Element {
    let busk = use_busk();
    let view = use_memo(move || busk.read().view);
    let fire = use_callback(move |()| {
        let view = busk.peek().view;
        for press in badge_held(view) {
            send.call(press);
        }
    });
    rsx! {
        Guarded { class: "gn-cell view v-{view().name().to_lowercase()}", ms: BADGE_HOLD_MS, on_fire: fire, hint: "Hold for Live · Queued · Blind", title: "Hold to change when a press lands", "data-console-press": "badge",
            span { class: "gn-lamp on" }
            b { {badge(view())} }
        }
    }
}

/// The view, and what waits for GO, on the pages that aren't the live one
/// (which has both of its own): over the stage's foot, or a row of its own
/// while something waits or the stage is off.
#[component]
pub fn ViewBar(send: Callback<BuskPress>) -> Element {
    let busk = use_busk();
    let waiting = use_memo(move || busk.read().pending.count());
    let count = waiting();
    let back = use_memo(move || !busk.read().history.is_empty());
    rsx! {
        div { class: "gn-viewbar", "data-waiting": "{count}",
            ViewKey { send }
            if back() {
                button { class: "gn-key back", title: "Back to the look before", "data-live-press": "back", onclick: move |_| send.call(BuskPress::Change { change: Change::Back, at: now_ms() }), Icon { name: I::Undo, size: 20 } }
            }
            if count > 0 {
                b { "{count} waiting" }
                button { class: "gn-key", "data-live-press": "discard", onclick: move |_| send.call(BuskPress::ClearPending), "Discard" }
                button { class: "gn-key on", "data-live-press": "status-go", onclick: move |_| send.call(BuskPress::Go), "GO" }
            }
        }
    }
}

/// How much of the stage is lit, from Dark to All; on Lead, where lead is.
#[component]
fn FocusRow(here: Here) -> Element {
    let now = here.busk.read();
    let focus = shown_focus(&now);
    let leads = now.pending.leads.clone().unwrap_or(now.leads.clone());
    let mut ui = here.ui;
    let waits = now.pending.focus.is_some();
    rsx! {
        div { class: "gn-seg focus", role: "tablist", "data-waits": waits,
            for each in Focus::ALL {
                button { key: "{each.name()}", role: "tab", "aria-selected": if each == focus { "true" } else { "false" }, "data-console-focus": "{each.name()}",
                    onclick: move |_| {
                        let again = each == Focus::Lead && focus == Focus::Lead;
                        if !again {
                            here.change(Change::Focus(each.at()));
                        }
                        let open = each == Focus::Lead && !(again && ui.peek().leads);
                        ui.write().leads = open;
                    },
                    if each == Focus::Lead && !leads.is_empty() { {leads.join(" + ")} } else { "{each.name()}" }
                }
            }
            if now.taken.focus { Yours { on: true } }
        }
    }
}

/// Where lead is: the stage's points, over the stage's foot on a phone.
#[component]
fn Points(here: Here) -> Element {
    let now = here.busk.read();
    let leads = now.pending.leads.clone().unwrap_or(now.leads.clone());
    let points = here.desk.read().points.clone();
    let open = here.ui.read().leads && shown_focus(&now) == Focus::Lead;
    rsx! {
        if open && !points.is_empty() {
            div { class: "gn-points", "data-console-pop": "focus",
                for point in points {
                    {
                        let on = leads.contains(&point);
                        let next: Vec<String> = if on { leads.iter().filter(|each| **each != point).cloned().collect() } else { leads.iter().cloned().chain(std::iter::once(point.clone())).collect() };
                        rsx! {
                            button { key: "{point}", "aria-pressed": "{on}", "data-console-lead": "{point}", onclick: move |_| here.change(Change::Leads(next.clone())), "{point}" }
                        }
                    }
                }
            }
        }
    }
}

/// Back, GO (what goes out) and Auto.
#[component]
fn Go(here: Here) -> Element {
    let say = Say::here();
    let now = here.busk.read();
    let steps = steps_of(&here.desk.read(), &now);
    let (lit, head, under) = go_words(&now, |energy| steps.label(energy));
    let follow = now.auto && now.plan_mode && now.taken.any();
    rsx! {
        div { class: "gn-row go",
            button { class: "gn-key undo", disabled: now.history.is_empty(), "data-console-press": "back",
                // Blitz presses a disabled button all the same.
                onclick: move |_| if !here.busk.peek().history.is_empty() { here.change(Change::Back) },
                Icon { name: I::Undo, size: 20 }
                "Back"
            }
            button { class: if lit { "gn-key go lit" } else { "gn-key go" }, "data-console-press": "go",
                onclick: move |_| {
                    let busk = here.busk.peek().clone();
                    if busk.pending.count() > 0 {
                        here.send.call(BuskPress::Go);
                    } else if busk.auto && busk.plan_mode {
                        say.say("Not yet: GO to the plan's next section");
                    } else if busk.auto {
                        here.ask.call(LightAsk::AutoGo);
                    }
                },
                b { "GO" }
                span { class: "gn-go-words",
                    if !head.is_empty() { span { class: "gn-k", "{head}" } }
                    span { class: if lit { "what" } else { "what none" }, "{under}" }
                }
            }
            if follow {
                button { class: "gn-key follow", "data-console-press": "follow", onclick: move |_| here.send.call(BuskPress::FollowPlan), "Follow" br {} "plan" }
            }
            button { class: "gn-key auto", "aria-pressed": "{now.auto}", "data-console-press": "auto", "data-console-on": "{now.auto}", onclick: move |_| here.send.call(BuskPress::Auto),
                span { class: if now.auto { "gn-lamp on" } else { "gn-lamp" } }
                "Auto"
            }
        }
    }
}

/// The energy fader: the look's own steps along it.
#[component]
fn Energy(here: Here) -> Element {
    let now = here.busk.read();
    let steps = steps_of(&here.desk.read(), &now);
    let energy = shown_energy(&now);
    let on = steps.current(energy);
    rsx! {
        div { class: "gn-energy", "data-console-fader": "energy",
            div { class: "gn-energy-head",
                span { class: "gn-k", "Energy" Yours { on: now.taken.energy } }
                b { "data-console-step": "{steps.label(energy)}", {format!("{}", (energy * 100.0).round())} }
            }
            div { class: "gn-energy-track",
                Fader { name: "Energy", value: energy, reads: "", upright: true, class: "energy", rest: 0.5, queued: now.pending.energy,
                    set: move |value: f32| if (value - shown_energy(&here.busk.peek())).abs() > 1e-4 { here.change(Change::Energy(value)) },
                }
                div { class: "gn-steps",
                    for (n , (name , at)) in steps.0.iter().cloned().enumerate() {
                        button { key: "{n}", class: if on == Some(n) { "on" } else { "" }, style: "bottom:{at * 100.0:.1}%;", "data-console-energy": "{name}", onclick: move |_| here.change(Change::Energy(at)), span { "{name}" } }
                    }
                }
            }
        }
    }
}

/// Over the page, where a phone has the stage: the opened action's
/// controls, so the pads under the thumbs stay where they are.
#[component]
fn Panel(here: Here) -> Element {
    let open = use_memo(move || here.ui.read().panel);
    rsx! {
        if let Some(action) = open() {
            Controls_ { key: "{action.word()}", here, action }
        }
    }
}

/// The tempo: tapped, halved, doubled, its beat 1 and its meter.
#[component]
fn Tempo(here: Here) -> Element {
    let busk = here.busk;
    // The beat it's on, told when it changes and no oftener.
    let mut beat = use_signal(|| 0_usize);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(30)).await;
            let now = beat_in_bar(&busk.peek(), now_ms());
            if *beat.peek() != now {
                beat.set(now);
            }
        }
    });
    let now = busk.read();
    let meter = meter_of(now.beats_a_bar);
    let (name, groups) = METERS[meter];
    let bpm = (now.bpm * f64::from(now.time.factor())).round();
    let beats: usize = groups.iter().map(|n| usize::from(*n)).sum();
    let time = move |time: TimeScale| here.send.call(BuskPress::Time(time));
    rsx! {
        div { class: "gn-tempo", "data-console-panel": "tempo",
            button { class: "gn-tap", "data-console-press": "tap", onpointerdown: move |_| here.send.call(BuskPress::Tap(now_ms())),
                b { "{bpm}" }
                span { class: "gn-beats",
                    for n in 0..beats {
                        span { key: "{n}", class: if n == beat() { "on" } else { "" } }
                    }
                }
            }
            button { "aria-pressed": "{now.time == TimeScale::Half}", title: "Half time", "data-console-press": "half", onclick: move |_| time(TimeScale::Half), "½" }
            button { "aria-pressed": "{now.time == TimeScale::Double}", title: "Double time", "data-console-press": "double", onclick: move |_| time(TimeScale::Double), "×2" }
            button { title: "Beat 1 is now", "data-console-press": "downbeat", onclick: move |_| here.send.call(BuskPress::Downbeat(now_ms())), "1" }
            button { title: "Meter", "data-console-press": "meter",
                onclick: move |_| {
                    let next = METERS[(meter + 1) % METERS.len()];
                    here.send.call(BuskPress::Meter(f64::from(next.1.iter().sum::<u8>())));
                },
                "{name}"
            }
        }
    }
}

/// An action's main control set to `value`.
fn main_set(here: Here, action: Action, value: f32) {
    let mut ui = here.ui;
    match action {
        Action::Fill => ui.write().controls.fill_after = value,
        Action::Build => {
            ui.write().controls.build = value;
            here.send.call(BuskPress::BuildFader(value));
        }
        Action::Groove => here.send.call(BuskPress::GrooveBeats(ring_beats(value))),
        Action::Stop => ui.write().controls.settle = value,
        Action::Ending => {
            ui.write().controls.swell = value;
            here.send.call(BuskPress::Swell(value));
        }
        Action::Hit => {}
    }
}

/// The opened action's controls, in its colour: Latch, the effect it plays,
/// its main fader and its second choice; Hit's are its hits.
#[component]
fn Controls_(here: Here, action: Action) -> Element {
    let say = Say::here();
    let mut ui = here.ui;
    let state = ui.read();
    let busk = here.busk.read();
    let offers = here.offers.read();
    let n = slot(action);
    let latched = state.latch.contains(&action);
    let running = action.running(&busk);
    let pin = state.pins.get(&n).cloned();
    let palette = offers.choices[n].choices.clone();
    let generic = offers.choices[n].name.clone();
    let next = offers.next[n].clone();
    let controls = state.controls.clone();
    let steps = steps_of(&here.desk.read(), &busk);
    rsx! {
        div { class: "gn-controls a-{action.class()}", "data-console-panel": "{action.word()}",
            div { class: "gn-controls-head",
                b { {action.label().replace('\n', " ")} }
                if !matches!(action, Action::Groove | Action::Hit) {
                    {
                        let shown = if running { action.playing(&busk) } else { pin.as_ref().map(|item| item.name().to_owned()).or_else(|| next.as_ref().map(|each| each.item.name().to_owned())) };
                        let shown = shown.unwrap_or_else(|| if generic.is_empty() { "No effects".to_owned() } else { generic.clone() });
                        let (_, tag) = tag_of(running, pin.is_some());
                        let from = pin.clone().or_else(|| next.as_ref().map(|each| each.item.clone()));
                        let choices = palette.clone();
                        let step = use_callback(move |by: isize| {
                            match stepped(&choices, from.as_ref(), by) {
                                Some(item) => { ui.write().pins.insert(n, item); }
                                None => say.say("No effects to pick here"),
                            }
                        });
                        rsx! {
                            div { class: "gn-picker",
                                button { title: "The one before", "data-console-pick": "-1", onclick: move |_| step.call(-1), Icon { name: I::ChevLeft, size: 18 } }
                                button { class: "name", title: "Tap for random", "data-console-pick": "0", onclick: move |_| { ui.write().pins.remove(&n); },
                                    b { "{shown}" }
                                    span { class: "gn-k", "{tag}" }
                                }
                                button { title: "The next", "data-console-pick": "1", onclick: move |_| step.call(1), Icon { name: I::ChevRight, size: 18 } }
                            }
                        }
                    }
                }
                button { "aria-pressed": "{latched}", "data-console-press": "latch",
                    onclick: move |_| {
                        if ui.peek().latch.contains(&action) {
                            ui.write().latch.retain(|each| *each != action);
                            here.stop(action);
                        } else {
                            ui.write().latch.push(action);
                        }
                    },
                    "Latch"
                }
                button { class: "x", title: "Close", "data-console-press": "close", onclick: move |_| ui.write().panel = None, Icon { name: I::X, size: 18 } }
            }
            if action == Action::Hit {
                {
                    let inside: Vec<(FxItem, bool)> = offers.hits.iter().map(|hit| (hit.item.clone(), palette.iter().any(|each| each.item == hit.item))).collect();
                    let (first, rest): (Vec<_>, Vec<_>) = inside.into_iter().partition(|(_, inside)| *inside);
                    rsx! {
                        div { class: "gn-hits",
                            button { "aria-pressed": "{pin.is_none()}", "data-console-hit": "", onclick: move |_| { ui.write().pins.remove(&n); }, "Random" }
                            for (item , inside) in first.into_iter().chain(rest) {
                                {
                                    let on = pin.as_ref() == Some(&item);
                                    let name = item.name().to_owned();
                                    rsx! {
                                        button { key: "{name}", class: if inside { "" } else { "out" }, "aria-pressed": "{on}", "data-console-hit": "{name}", onclick: move |_| { ui.write().pins.insert(n, item.clone()); }, "{name}" }
                                    }
                                }
                            }
                        }
                    }
                }
            } else {
                {
                    let percent = |value: f32| format!("{}%", (value * 100.0).round());
                    let (label, value, reads, rest): (&'static str, f32, String, f32) = match action {
                        Action::Fill => ("Energy after", controls.fill_after, steps.label(controls.fill_after), Controls::default().fill_after),
                        Action::Build => {
                            let value = busk.build.as_ref().map_or(controls.build, |build| build.strength);
                            ("Strength", value, percent(value), 0.0)
                        }
                        Action::Groove => {
                            let value = ring_of(busk.groove_beats);
                            ("Ring", value, percent(value), ring_of(2.0))
                        }
                        Action::Stop => ("Settle level", controls.settle, percent(controls.settle), Controls::default().settle),
                        _ => {
                            let value = busk.ending.as_ref().map_or(controls.swell, |ending| ending.strength);
                            ("Swell", value, percent(value), Controls::default().swell)
                        }
                    };
                    rsx! { Fader { name: label, value, reads, rest, class: "main", set: move |value| main_set(here, action, value) } }
                }
                Second { here, action }
            }
        }
    }
}

/// An action's second control: a build's bars, where a stop settles, the
/// ending's crash.
#[component]
fn Second(here: Here, action: Action) -> Element {
    let say = Say::here();
    let mut ui = here.ui;
    let controls = ui.read().controls.clone();
    let length = here.busk.read().build_length;
    let named = |words: &[&'static str]| words.iter().map(|word| (*word, (*word).to_owned())).collect::<Vec<_>>();
    match action {
        Action::Build => rsx! {
            Seg { mark: "bars", options: BARS.iter().map(|(word, bars)| (*bars, (*word).to_owned())).collect::<Vec<_>>(), on: length, pick: move |bars| here.send.call(BuskPress::BuildLength(bars)) }
        },
        Action::Groove => rsx! {
            Seg { mark: "settle", options: named(&SETTLES), on: controls.groove_settle,
                pick: move |word| {
                    ui.write().controls.groove_settle = word;
                    say.say("Not yet: it settles where the engine's ring ends (20%)");
                },
            }
        },
        Action::Stop => rsx! {
            Seg { mark: "drop", options: named(&DROPS), on: controls.drop,
                pick: move |word| {
                    ui.write().controls.drop = word;
                    say.say("Not yet: Stop always snaps");
                },
            }
        },
        Action::Ending => rsx! {
            Seg { mark: "crash", options: named(&CRASH), on: if controls.crash { CRASH_ON } else { "Off" }, pick: move |word: &'static str| ui.write().controls.crash = word == CRASH_ON }
        },
        Action::Hit | Action::Fill => rsx! {},
    }
}

/// A pad a finger is on: which, and how far it has slid toward the lock.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Down {
    action: Action,
    gesture: Gesture,
    y: f64,
}

/// The six actions: held to play, slid up to lock.
#[component]
fn Pads(here: Here) -> Element {
    let down = use_signal(Vec::<Down>::new);
    rsx! {
        div { class: "gn-pads",
            for action in Action::ALL {
                Pad { key: "{action.word()}", here, action, down }
            }
        }
    }
}

#[component]
fn Pad(here: Here, action: Action, down: Signal<Vec<Down>>) -> Element {
    let grab = Grab::here();
    let say = Say::here();
    let mut ui = here.ui;
    let mut down = down;
    let running = use_memo(move || action.running(&here.busk.read()));
    let under = use_memo(move || here.offers.read().under(action, &here.busk.read()));
    let strength = use_memo(move || {
        if action == Action::Build {
            here.busk.read().build.as_ref().map(|build| (build.strength * 100.0).round())
        } else {
            None
        }
    });
    let kept = use_memo(move || {
        (
            ui.read().latch.contains(&action),
            ui.read().locked.contains(&action),
            ui.read().panel == Some(action),
        )
    });
    let toward = use_memo(move || {
        down.read()
            .iter()
            .find(|each| each.action == action)
            .map(|each| each.gesture.toward_lock(each.y))
    });
    let moved = use_callback(move |(_, y): (f64, f64)| {
        if let Some(each) = down.write().iter_mut().find(|each| each.action == action) {
            each.gesture = each.gesture.moved(y);
            each.y = y;
        }
    });
    let done = use_callback(move |()| {
        let n = down.peek().iter().position(|each| each.action == action);
        let Some(n) = n else { return };
        let was = down.write().remove(n);
        if ui.peek().latch.contains(&action) {
            return;
        }
        if was.gesture.up(now_ms()) == Release::Lock {
            ui.write().locked.push(action);
        } else if action.running(&here.busk.peek()) {
            here.stop(action);
        }
    });
    // Another page shown with a finger on the pad: let go, as lifting it does.
    use_drop(move || {
        grab.forget(Held { moved, done });
        let held = down.try_peek().is_ok_and(|down| down.iter().any(|each| each.action == action));
        if held && !ui.peek().latch.contains(&action) && action.running(&here.busk.peek()) {
            here.stop(action);
        }
    });
    let (latched, locked, open) = kept();
    let sliding = toward();
    let class = format!(
        "gn-pad a-{}{}{}{}",
        action.class(),
        if running() { " running" } else { "" },
        if latched { " latched" } else { "" },
        if locked { " locked" } else { "" }
    );
    let state = match sliding {
        Some(t) if t >= 1.0 => "Let go to lock",
        Some(t) if t > 0.15 => "Slide to lock",
        _ if locked => "Locked",
        _ if latched => "Latch",
        _ => "",
    };
    rsx! {
        div { class,
            button { class: "gn-pad-hit", "data-console-act": "{action.word()}", "data-console-on": "{running()}", "data-console-locked": "{locked}",
                onpointerdown: move |event: PointerEvent| {
                    let going = action.running(&here.busk.peek());
                    let held_on = ui.peek().latch.contains(&action) || ui.peek().locked.contains(&action);
                    if held_on && going {
                        ui.write().locked.retain(|each| *each != action);
                        here.stop(action);
                        return;
                    }
                    // Finished by itself since: no longer held on.
                    if ui.peek().locked.contains(&action) {
                        ui.write().locked.retain(|each| *each != action);
                    }
                    if here.start(action) {
                        let y = event.client_coordinates().y;
                        down.write().push(Down { action, gesture: Gesture::down(y, now_ms()), y });
                        grab.hold(event.pointer_id(), Held { moved, done });
                    } else {
                        say.say("No effect to play here");
                    }
                },
                if let Some(strength) = strength() {
                    span { class: "gn-pad-fill", style: "width:{strength}%;" }
                }
                if let Some(t) = sliding {
                    span { class: if t >= 1.0 { "gn-pad-lock armed" } else { "gn-pad-lock" }, "data-console-lock": "{(t * 100.0).round()}", style: "height:{(t * 100.0).round()}%;" }
                }
                b { {action.label().replace('\n', " ")} }
                span { class: "gn-pad-under", if state.is_empty() { {under().unwrap_or_default()} } else { "{state}" } }
            }
            button { class: "gn-pad-sel", "aria-pressed": "{open}", title: "Its controls", "data-console-sel": "{action.word()}",
                onclick: move |_| {
                    let open = ui.peek().panel == Some(action);
                    ui.write().panel = (!open).then_some(action);
                },
                Icon { name: I::Sliders, size: 16 }
            }
        }
    }
}

/// Walk-in and blue out (black out is the strip's), talking, and More.
#[component]
fn Holds(here: Here) -> Element {
    let mut ui = here.ui;
    let now = here.busk.read();
    let off = masters_warning(&now, &now.cues.name().to_lowercase());
    rsx! {
        div { class: "gn-row holds",
            for hold in [Hold::WalkIn, Hold::BlueOut] {
                HoldKey { key: "{hold_word(hold)}", here, hold, on: now.hold == Some(hold) }
            }
            button { class: "gn-key", "aria-pressed": "{now.talking}", "data-console-press": "talking", "data-console-on": "{now.talking}", onclick: move |_| here.send.call(BuskPress::Talking),
                Icon { name: I::Mic, size: 18 }
                "Talking"
            }
            button { class: if off.is_empty() { "gn-key o-more" } else { "gn-key o-more changed" }, "data-console-press": "masters", onclick: move |_| ui.write().more = true,
                Icon { name: I::Sliders, size: 18 }
                span { class: "gn-more-words", "More" if !off.is_empty() { i { "{off}" } } }
            }
        }
    }
}

/// A hold: held to fire, so nothing brushing it changes the room.
#[component]
fn HoldKey(here: Here, hold: Hold, on: bool) -> Element {
    rsx! {
        Guarded { class: if on { "gn-key hold on" } else { "gn-key hold" }, ms: HOLD_MS, hint: "Hold to fire", title: "Hold to fire",
            on_fire: move |()| here.send.call(BuskPress::Hold(hold)),
            "data-console-hold": "{hold_word(hold)}", "data-console-hold-id": hold_word(hold).to_lowercase().replace(' ', "-"), "data-console-on": "{on}",
            span { class: if on { "gn-lamp on" } else { "gn-lamp" }, style: "--c:{hold_colour(hold)};" }
            "{hold_word(hold)}"
        }
    }
}

/// A master's place on its fader, 0 to 1, and what each place presses.
fn master_at(fader: MasterFader, busk: &Busk) -> f32 {
    match fader {
        MasterFader::Intensity => busk.masters.intensity,
        MasterFader::Size => busk.masters.fx_size,
        MasterFader::Speed => busk.masters.fx_speed / 2.0,
        MasterFader::Fade => fader.value(busk) / (FADES.len() - 1) as f32,
    }
}

fn master_press(fader: MasterFader, at: f32) -> BuskPress {
    match fader {
        MasterFader::Intensity => fader.press(at - 1.0).0,
        MasterFader::Size => fader.press(at).0,
        MasterFader::Speed => fader.press(at * 2.0).0,
        MasterFader::Fade => fader.press(at * (FADES.len() - 1) as f32).0,
    }
}

/// What a master rests at.
fn master_rest(fader: MasterFader) -> f32 {
    match fader {
        MasterFader::Intensity | MasterFader::Size => 1.0,
        MasterFader::Speed => 0.5,
        MasterFader::Fade => 0.0,
    }
}

/// More: the masters, the song's cues, the auto mode, the next colour.
#[component]
fn More(here: Here) -> Element {
    let mut ui = here.ui;
    let now = here.busk.read();
    let reset = use_callback(move |()| {
        here.all(vec![
            BuskPress::Master(Master::Intensity, 1.0),
            BuskPress::Master(Master::FxSize, 1.0),
            BuskPress::Master(Master::FxSpeed, 1.0),
            BuskPress::Crossfade(Crossfade::Snap),
            BuskPress::SongCues(SongCues::All),
        ]);
    });
    let plan = now.plan_mode;
    rsx! {
        div { class: "gn-more", "data-console-masters": "",
            div { class: "gn-more-head",
                b { "Masters" }
                Guarded { class: "gn-key reset", ms: RESET_MS, on_fire: reset, hint: "Hold to reset every master", "data-console-press": "reset", "Reset" }
                button { class: "gn-key close", "data-console-press": "done", onclick: move |_| ui.write().more = false, "Done" }
            }
            div { class: "gn-masters",
                for fader in MasterFader::ALL {
                    {
                        let value = master_at(fader, &now);
                        let (word, reads) = match fader {
                            MasterFader::Intensity => ("Intensity", format!("{}%", (value * 100.0).round())),
                            MasterFader::Size => ("FX size", fader.reads(fader.value(&now))),
                            MasterFader::Speed => ("FX speed", fader.reads(fader.value(&now))),
                            MasterFader::Fade => ("Fade", now.crossfade.name()),
                        };
                        rsx! {
                            div { key: "{word}", class: "gn-master", "data-console-master": "{fader.name()}",
                                Fader { name: word, value, reads, rest: master_rest(fader), upright: true, set: move |at| here.send.call(master_press(fader, at)) }
                            }
                        }
                    }
                }
            }
            div { class: "gn-more-line",
                span { class: "gn-k", "Song cues" }
                Seg { mark: "cues", options: SongCues::ALL.iter().map(|each| (*each, each.name().to_owned())).collect::<Vec<_>>(), on: now.cues, pick: move |each| here.send.call(BuskPress::SongCues(each)) }
                button { class: "gn-key", "data-console-press": "back-to-song", onclick: move |_| here.send.call(BuskPress::BackToSong), "Back to song" }
            }
            div { class: "gn-more-line",
                span { class: "gn-k", "Auto" }
                Seg { mark: "auto", options: vec![(true, "Plan".to_owned()), (false, "Improvise".to_owned())], on: plan,
                    pick: move |want: bool| if want != here.busk.peek().plan_mode { here.send.call(BuskPress::PlanMode) },
                }
                button { class: "gn-key", disabled: !now.auto || plan, "data-console-press": "reroll", onclick: move |_| if here.busk.peek().auto && !here.busk.peek().plan_mode { here.ask.call(LightAsk::Reroll) }, "New pick" }
            }
            div { class: "gn-more-line",
                span { class: "gn-k", "Colour" }
                button { class: "gn-key", "data-console-press": "next-colour", onclick: move |_| here.change(Change::NextColour), "Next colour" }
                button { class: "gn-key", "aria-pressed": "{now.colour_on_hit}", "data-console-press": "colour-on-hit", onclick: move |_| here.send.call(BuskPress::ColourOnHit), "On each hit" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_master_at_rest_presses_what_reset_does() {
        assert_eq!(master_press(MasterFader::Intensity, 1.0), BuskPress::Master(Master::Intensity, 1.0));
        assert_eq!(master_press(MasterFader::Size, 1.0), BuskPress::Master(Master::FxSize, 1.0));
        assert_eq!(master_press(MasterFader::Speed, 0.5), BuskPress::Master(Master::FxSpeed, 1.0));
        assert_eq!(master_press(MasterFader::Fade, 0.0), BuskPress::Crossfade(Crossfade::Snap));
    }

    #[test]
    fn the_intensity_master_goes_all_the_way_down() {
        assert_eq!(master_press(MasterFader::Intensity, 0.0), BuskPress::Master(Master::Intensity, 0.0));
        let mut busk = Busk::default();
        busk.press(master_press(MasterFader::Intensity, 0.25));
        assert!((master_at(MasterFader::Intensity, &busk) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn every_action_has_an_offer_even_on_an_empty_desk() {
        let offers = Offers::of(&PhoneDesk::default(), &Busk::default(), &BTreeMap::new(), 0.0);
        assert_eq!(offers.choices.len(), Action::ALL.len());
        assert_eq!(offers.next.len(), Action::ALL.len());
    }
}
