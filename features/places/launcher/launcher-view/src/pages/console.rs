//! Ignition's Console: the owner's approved main phone page (the
//! prototype `console.html`, exactly), drawn under the stage view. Top to
//! bottom: the stage (the app's feed) with the venue, the link, the event
//! flash and the Live · Queued · Blind badge; Look | Colour; Focus |
//! Talking; Back | GO | Auto; the Energy fader beside the panel (the tempo,
//! or the opened action's controls) over the six executors; the holds; the
//! app's foot under it all. What each press does is
//! `launcher_model::console`'s, pressed on the shared busk.

use std::collections::BTreeMap;

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, Change, Focus, Hold, TimeScale, View};
use launcher_model::console::{
    self as model, Action, BADGE_HOLD_MS, BARS, CRASH, Controls, DROPS, HOLD_MS, METERS, MasterFader, RESET_MS, SETTLES, Steps, badge, badge_held, badge_words, beat_in_bar, dragged, go_words, hold_colour, hold_word, masters_warning, meter_of,
    ring_beats, ring_of, stepped, tag_of,
};
use launcher_model::desk::PhoneDesk;
use launcher_model::ignition::{IgnitionPress, Shows};
use launcher_model::live_fx::{FxItem, FxKind, LightAsk, Tagged};
use launcher_model::navigation::Tab;

use crate::pages::live::{now_ms, use_busk, use_send};

const STYLE: &str = include_str!("../../assets/console.css");

/// How long the flash stays, ms.
const FLASH_MS: u64 = 1600;

/// Each fader's height before it's measured, px (a 402×874 phone's).
const ENERGY_TRACK: f64 = 271.0;
const MASTER_TRACK: f64 = 300.0;
const ENC_WIDTH: f64 = 289.0;

/// What the page keeps of its own: the open panel, what's latched and
/// picked by hand, the actions' settings the busk doesn't keep, the
/// popovers, a guarded press arming, a drag.
#[derive(Debug, Clone, PartialEq, Default)]
struct Ui {
    panel: Option<Action>,
    latch: Vec<Action>,
    pins: BTreeMap<u8, FxItem>,
    controls: Controls,
    focus_pop: bool,
    venue_pop: bool,
    masters: bool,
    /// The executor a finger holds.
    held: Option<Action>,
    /// A guarded press arming, and its count (a later press cancels it).
    arming: Option<(&'static str, u64)>,
    drag: Option<Drag>,
}

/// A drag on a fader: which, where it started, its value then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Drag {
    on: Dragged,
    from: f32,
    at: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dragged {
    Energy,
    Main(u8),
    Master(u8),
}

fn slot(action: Action) -> u8 {
    Action::ALL.iter().position(|a| *a == action).unwrap_or(0) as u8
}

/// `data`'s length along its axis into `sizes` at `key`, once laid out.
fn measure_track(mut sizes: Signal<BTreeMap<&'static str, f64>>, key: &'static str, data: std::rc::Rc<MountedData>, vertical: bool) {
    spawn(async move {
        if let Ok(rect) = data.get_client_rect().await {
            let length = if vertical { rect.size.height } else { rect.size.width };
            if length >= model::TRACK_MIN && sizes.peek().get(key) != Some(&length) {
                sizes.write().insert(key, length);
            }
        }
    });
}

/// What's shown: in Live the room, else the room with what waits.
fn shown_energy(busk: &Busk) -> f32 {
    if busk.view == View::Live { busk.energy } else { busk.pending.energy.unwrap_or(busk.energy) }
}

fn shown_focus(busk: &Busk) -> f32 {
    if busk.view == View::Live { busk.focus } else { busk.pending.focus.unwrap_or(busk.focus) }
}

/// The Console. `feed` is the stage view (the app's), `feed_shown` whether
/// it's up; `venue` the venue the stage is; `shows` the song's light shows
/// (the venue button lists them), `on_show` a pick among them.
#[component]
pub fn Console(
    desk: PhoneDesk,
    on_light: Callback<LightAsk>,
    feed: Element,
    feed_shown: bool,
    on_toggle_feed: EventHandler<()>,
    #[props(default)] venue: Option<String>,
    #[props(default)] shows: Shows,
    #[props(default)] on_show: Option<Callback<IgnitionPress>>,
    /// The round trip to the desk, when one is measured.
    #[props(default)]
    link: Option<String>,
) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    // The default venues for the venue menu, the one playing marked.
    let venues: Vec<(&'static str, &'static str, bool)> = launcher_model::live_fx::VENUES.iter().map(|(id, name)| (*id, *name, venue.as_deref() == Some(*name))).collect();
    let chip = try_use_context::<crate::pages::live::LinkChip>();
    let mut ui = use_signal(Ui::default);
    let mut flash = use_signal(|| (String::new(), false, 0_u64));
    let say = use_callback(move |(words, nyet): (String, bool)| {
        let n = flash.peek().2 + 1;
        flash.set((words, nyet, n));
        spawn(async move {
            futures_timer::Delay::new(std::time::Duration::from_millis(FLASH_MS)).await;
            if flash.peek().2 == n {
                flash.write().0.clear();
            }
        });
    });
    let presses = use_callback(move |presses: Vec<BuskPress>| {
        for press in presses {
            send.call(press);
        }
    });
    let change = use_callback(move |change: Change| send.call(BuskPress::Change { change, at: now_ms() }));
    // A guarded press: fires after `ms` held; let go sooner, its hint.
    let arm = use_callback(move |(key, ms, fire): (&'static str, f64, Callback<()>)| {
        let n = ui.peek().arming.map_or(0, |(_, n)| n) + 1;
        ui.write().arming = Some((key, n));
        spawn(async move {
            futures_timer::Delay::new(std::time::Duration::from_millis(ms as u64)).await;
            if ui.peek().arming == Some((key, n)) {
                ui.write().arming = None;
                fire.call(());
            }
        });
    });
    let disarm = use_callback(move |(key, hint): (&'static str, Option<String>)| {
        if ui.peek().arming.is_some_and(|(k, _)| k == key) {
            ui.write().arming = None;
            if let Some(hint) = hint {
                say.call((hint, false));
            }
        }
    });
    // Sizes measured, for the relative drags: at mount (before layout on
    // Blitz, a size of 0, not believed: `model::track_length`) and again at
    // every press, so a fader's first drag has its track's real length.
    let sizes = use_signal(BTreeMap::<&'static str, f64>::new);
    let mut tracks = use_signal(BTreeMap::<&'static str, (std::rc::Rc<MountedData>, bool)>::new);
    let measure = move |key: &'static str, vertical: bool| {
        move |event: MountedEvent| {
            let data = event.data();
            tracks.write().insert(key, (data.clone(), vertical));
            measure_track(sizes, key, data, vertical);
        }
    };
    let remeasure = move |_: PointerEvent| {
        for (key, (data, vertical)) in tracks.peek().clone() {
            measure_track(sizes, key, data, vertical);
        }
    };

    let now = busk.read().clone();
    let state = ui.read().clone();
    let at = now_ms();
    let look = now.look.as_deref().and_then(|name| desk.look_named(name)).cloned();
    let steps = Steps(match &look {
        Some(look) if !look.steps.is_empty() => look.steps.iter().map(|s| (s.name.clone(), s.at)).collect(),
        _ => launcher_model::looks::evenly(&desk.levels()).into_iter().map(|s| (s.name, s.at)).collect(),
    });
    let energy = shown_energy(&now);
    let focus = Focus::nearest(shown_focus(&now));
    let preset = desk.presets.get(now.pending.preset.unwrap_or(now.preset)).cloned();
    let looked = now.pending.look.clone().unwrap_or(now.look.clone());
    // Nothing chosen reads quieter than a choice: state at a glance.
    let looks_none = looked.is_none();
    let look_name = looked.unwrap_or_else(|| "No look".to_owned());
    let leads = now.pending.leads.clone().unwrap_or(now.leads.clone());

    // Each action's palette (the look's band at the energy) and what it fires next.
    let resolved = |action: Action| -> launcher_model::desk::ActionChoices {
        match action.kind() {
            Some(FxKind::Swell) => {
                let swells = desk.action_choices(FxKind::Swell, now.look.as_deref(), now.energy);
                if swells.choices.is_empty() { desk.action_choices(FxKind::Final, now.look.as_deref(), now.energy) } else { swells }
            }
            Some(kind) => desk.action_choices(kind, now.look.as_deref(), now.energy),
            // Stop Groove freezes what plays: never the look's, always the generic one's.
            None => desk
                .generic_action("stop-groove")
                .map(|(source, generic)| launcher_model::desk::ActionChoices { choices: Vec::new(), source: Some(source), name: generic.name.clone() })
                .unwrap_or_default(),
        }
    };
    let resolutions: Vec<launcher_model::desk::ActionChoices> = Action::ALL.iter().map(|a| resolved(*a)).collect();
    let palettes: Vec<Vec<Tagged>> = resolutions.iter().map(|r| r.choices.clone()).collect();
    // What each button says it plays from: nothing for the look's own,
    // "Generic" (or "Mine") for a generic action.
    let sources: Vec<String> = resolutions.iter().map(|r| r.source.map_or("", |s| s.word()).to_owned()).collect();
    let next: Vec<Option<Tagged>> = Action::ALL
        .iter()
        .map(|a| a.kind().and_then(|kind| model::next_of(&now, &palettes[slot(*a) as usize], state.pins.get(&slot(*a)), if kind == FxKind::Swell { FxKind::Build } else { kind }, at)))
        .collect();
    let finals = {
        let f = desk.choices_at(FxKind::Final, now.look.as_deref(), now.energy);
        if f.is_empty() { palettes[0].clone() } else { f }
    };
    let crash = launcher_model::live_fx::next_fx(&now, FxKind::Final, &finals, at);
    let all_hits = desk.choices(FxKind::Hit, now.look.as_deref());

    let start = {
        let (next, crash, hits) = (next.clone(), crash.clone(), palettes[0].clone());
        move |action: Action| {
            let b = busk.peek().clone();
            let controls = ui.peek().controls.clone();
            let out = model::fire(action, &b, next[slot(action) as usize].clone(), &controls, crash.clone(), &hits, now_ms());
            if out.is_empty() {
                say.call((format!("{}: no effect to play here", action.word()), true));
                return false;
            }
            let latched = ui.peek().latch.contains(&action);
            presses.call(out);
            let fired = action.playing(&busk.peek()).or_else(|| busk.peek().audition.as_ref().map(|i| i.name().to_owned())).unwrap_or_default();
            say.call((format!("{} \"{fired}\"{}", action.word(), if latched { " latched" } else { "" }), false));
            true
        }
    };
    let stop = {
        let crash = crash.clone();
        use_callback(move |action: Action| {
            let b = busk.peek().clone();
            let controls = ui.peek().controls.clone();
            presses.call(model::release(action, &b, &controls, crash.clone(), now_ms()));
            say.call((format!("{} released", action.word()), false));
        })
    };

    // Guarded presses' fires.
    let badge_fire = use_callback(move |()| {
        let view = busk.peek().view;
        presses.call(badge_held(view));
        say.call((badge_words(busk.peek().view).to_owned(), false));
    });
    let hold_fires: Vec<Callback<()>> = Hold::ALL
        .iter()
        .map(|hold| {
            let hold = *hold;
            use_callback(move |()| {
                let on = busk.peek().hold != Some(hold);
                send.call(BuskPress::Hold(hold));
                let words = if on { format!("{} on", hold_word(hold)) } else { "Holds off: the look is back".to_owned() };
                say.call((words, false));
            })
        })
        .collect();
    let reset_fire = use_callback(move |()| {
        presses.call(vec![
            BuskPress::Master(launcher_model::busk::Master::Intensity, 1.0),
            BuskPress::Master(launcher_model::busk::Master::FxSize, 1.0),
            BuskPress::Master(launcher_model::busk::Master::FxSpeed, 1.0),
            BuskPress::Crossfade(launcher_model::busk::Crossfade::Snap),
            BuskPress::SongCues(launcher_model::busk::SongCues::All),
        ]);
        say.call(("Masters reset".to_owned(), false));
    });

    // The drags, followed on the whole page.
    let dragging = {
        let steps = steps.clone();
        move |event: PointerEvent| {
            let Some(drag) = ui.peek().drag else { return };
            let y = event.client_coordinates().y;
            let x = event.client_coordinates().x;
            match drag.on {
                Dragged::Energy => {
                    let h = model::track_length(sizes.peek().get("energy").copied(), ENERGY_TRACK);
                    let v = dragged(drag.from, drag.at, y, h);
                    if (v - shown_energy(&busk.peek())).abs() > 1e-4 {
                        change.call(Change::Energy(v));
                        let waits = if busk.peek().view == View::Live { "" } else { "  [waits for GO]" };
                        say.call((format!("Energy {} · {}{waits}", (v * 100.0).round(), steps.label(v)), false));
                    }
                }
                Dragged::Main(n) => {
                    let w = model::track_length(sizes.peek().get("enc").copied(), ENC_WIDTH);
                    let v = dragged(drag.from, -drag.at, -x, w);
                    main_set(Action::ALL[n as usize], v, ui, send);
                }
                Dragged::Master(n) => {
                    let fader = MasterFader::ALL[n as usize];
                    let (lo, hi, _) = fader.range();
                    let h = model::track_length(sizes.peek().get("master").copied(), MASTER_TRACK);
                    let mut v = (drag.from - ((y - drag.at) / h) as f32 * (hi - lo)).clamp(lo, hi);
                    if fader == MasterFader::Fade {
                        v = v.round();
                    }
                    let (press, whole) = fader.press(v);
                    send.call(press);
                    if !whole {
                        say.call((format!("Not yet: {} above 100% (the engine stops there)", fader.name()), true));
                    }
                }
            }
        }
    };
    let end_drag = move |_| {
        if let Some(Drag { on: Dragged::Main(n), .. }) = ui.peek().drag {
            let action = Action::ALL[n as usize];
            if action == Action::Stop {
                say.call(("Not yet: Stop's settle level is the engine's own (25%)".to_owned(), true));
            }
        }
        ui.write().drag = None;
    };

    let view_class = match now.view {
        View::Live => "",
        View::Queued => " v-queued",
        View::Blind => " v-blind",
    };
    let root = format!("cn{view_class}{}{}", if now.auto { " auto-on" } else { "" }, if feed_shown { "" } else { " nostage" });
    let (lit, gok, gosub) = go_words(&now, |v| steps.label(v));
    let flash_now = flash.read().clone();
    let arming = state.arming.map(|(k, _)| k);
    let cur_step = steps.current(energy);
    let fade = steps.fade();
    let warn = masters_warning(&now, &now.cues.name().to_lowercase());

    rsx! {
        style { {STYLE} }
        div { class: "{root}", "data-console": "", "data-console-view": "{now.view.name()}",
            onpointerdown: remeasure,
            onpointermove: dragging,
            onpointerup: end_drag,
            onpointerleave: end_drag,
            onclick: move |_| {},
            // ---- the stage ----
            div { class: "cn-stage",
                if feed_shown {
                    div { class: "cn-feed", {feed} }
                }
                div { class: "cn-strip",
                    button { class: "cn-venue", "data-console-press": "venue",
                        onclick: move |_| { let open = !ui.peek().venue_pop; ui.write().venue_pop = open; ui.write().focus_pop = false; },
                        {venue.clone().unwrap_or_else(|| "No venue".to_owned())}
                        span { class: "cn-chev", svg { view_box: "0 0 12 12", width: "10", height: "10", fill: "none", stroke: "currentColor", stroke_width: "1.6", path { d: "M3 4.5 6 7.5 9 4.5" } } }
                    }
                    div { class: if flash_now.0.is_empty() { "cn-flash" } else if flash_now.1 { "cn-flash show nyet" } else { "cn-flash show" }, "data-console-flash": "{flash_now.0}", "{flash_now.0}" }
                    {
                        let shown = chip.and_then(|crate::pages::live::LinkChip(shown, _)| shown());
                        let pressed = chip.and_then(|crate::pages::live::LinkChip(_, press)| press);
                        let (words, dot) = shown.unwrap_or_else(|| (link.clone().unwrap_or_else(|| "local".to_owned()), "green".to_owned()));
                        rsx! {
                            div { class: "cn-link", title: "The link to the lights", "data-console-link": "{dot}",
                                onclick: move |_| if let Some(press) = pressed { press.call(()) },
                                span { class: "cn-led on {dot}" }
                                span { "{words}" }
                            }
                        }
                    }
                    if !feed_shown {
                        button { class: "cn-showstage", title: "Show the stage view", "data-console-press": "show-stage", onclick: move |_| on_toggle_feed.call(()), svg { view_box: "0 0 12 12", width: "12", height: "12", fill: "none", stroke: "currentColor", stroke_width: "1.4", path { d: "M3 4.5 6 7.5 9 4.5" } } }
                    }
                    button { class: if arming == Some("badge") { "cn-vbadge arming" } else { "cn-vbadge" }, style: "--hold:{BADGE_HOLD_MS}ms;",
                        title: "Hold to change: Live → Queued → Blind", "data-console-press": "badge",
                        onpointerdown: move |_| arm.call(("badge", BADGE_HOLD_MS, badge_fire)),
                        onpointerup: move |_| disarm.call(("badge", Some("Hold the badge to change Live · Queued · Blind".to_owned()))),
                        onpointerleave: move |_| disarm.call(("badge", None)),
                        span { class: "cn-led on" }
                        span { {badge(now.view)} }
                        span { class: "cn-arm" }
                    }
                }
                if feed_shown {
                    button { class: "cn-hidestage", title: "Hide the stage view", "data-console-press": "hide-stage", onclick: move |_| on_toggle_feed.call(()), svg { view_box: "0 0 12 12", width: "12", height: "12", fill: "none", stroke: "currentColor", stroke_width: "1.4", path { d: "M3 7.5 6 4.5 9 7.5" } } }
                }
            }
            // ---- the controls ----
            div { class: "cn-ctl",
                div { class: "cn-grid cn-lookrow",
                    button { class: "cn-cell s12", "data-console-press": "look", onclick: move |_| on_light.call(LightAsk::Open(Tab::Looks)),
                        if now.taken.look { span { class: "cn-own you", "YOU" } } else { span { class: "cn-own" } }
                        span { class: "cn-k", "Look" }
                        span { class: if looks_none { "cn-val none" } else { "cn-val" }, "data-console-look": "{look_name}", "{look_name}" }
                    }
                    button { class: "cn-cell s34", "data-console-press": "colour", onclick: move |_| on_light.call(LightAsk::Open(Tab::LightColours)),
                        span { class: "cn-swatches",
                            for (n , (_ , css)) in preset.as_ref().map(|p| p.colours.clone()).unwrap_or_default().into_iter().take(4).enumerate() {
                                span { key: "{n}", style: "background:{css};", {["B", "A", "F", "H"][n]} }
                            }
                        }
                        span { class: if preset.is_none() { "cn-val none" } else { "cn-val" }, {preset.as_ref().map_or_else(|| "No preset".to_owned(), |p| p.name.clone())} }
                    }
                }
                div { class: "cn-grid cn-focusrow",
                    button { class: "cn-cell s13", "data-console-press": "focus",
                        onclick: move |_| { let open = !ui.peek().focus_pop; ui.write().focus_pop = open; ui.write().venue_pop = false; },
                        if now.taken.focus { span { class: "cn-own you", "YOU" } } else { span { class: "cn-own" } }
                        span { class: "cn-k", "Focus" }
                        span { class: "cn-val",
                            {if focus == Focus::Lead { format!("Lead · {}", if leads.is_empty() { "—".to_owned() } else { leads.join(" + ") }) } else { focus.name().to_owned() }}
                        }
                        span { class: "cn-dd", "▾" }
                    }
                    button { class: if now.talking { "cn-cell cn-talk s4 on" } else { "cn-cell cn-talk s4" }, "data-console-press": "talking", "data-console-on": "{now.talking}",
                        onclick: move |_| {
                            // Said from before the press: on a phone the busk comes back later.
                            let on = !busk.peek().talking;
                            send.call(BuskPress::Talking);
                            say.call((if on { "Talking on" } else { "Talking off" }.to_owned(), false));
                        },
                        span { class: if now.talking { "cn-led on" } else { "cn-led" } }
                        "Talking"
                    }
                }
                div { class: "cn-grid cn-gorow",
                    button { class: if now.history.is_empty() { "cn-key s1 off" } else { "cn-key s1" }, "data-console-press": "back",
                        onclick: move |_| {
                            if !busk.peek().history.is_empty() {
                                change.call(Change::Back);
                                say.call(("BACK".to_owned(), false));
                            }
                        },
                        "BACK"
                    }
                    button { class: if lit { "cn-key cn-go s23 lit" } else { "cn-key cn-go s23" }, "data-console-press": "go",
                        onclick: move |_| {
                            let b = busk.peek().clone();
                            let n = b.pending.count();
                            if n > 0 {
                                send.call(BuskPress::Go);
                                say.call((format!("GO · {n} change{} out", if n > 1 { "s" } else { "" }), false));
                            } else if b.auto && b.plan_mode {
                                say.call(("Not yet: GO to the plan's next section".to_owned(), true));
                            } else if b.auto {
                                on_light.call(LightAsk::AutoGo);
                                say.call(("GO · Auto's next look".to_owned(), false));
                            } else {
                                say.call(("Nothing waits for GO".to_owned(), false));
                            }
                        },
                        span { class: "cn-gol", "GO" }
                        span { class: "cn-gor",
                            if !gok.is_empty() {
                                span { class: "cn-k", "{gok}" }
                            }
                            b { class: if lit { "" } else { "none" }, "{gosub}" }
                        }
                    }
                    div { class: "cn-autocol s4",
                        button { class: if now.auto { "cn-key cn-autok on" } else { "cn-key cn-autok" }, "data-console-press": "auto", "data-console-on": "{now.auto}",
                            onclick: move |_| {
                                let mut b = busk.peek().clone();
                                send.call(BuskPress::Auto);
                                b.auto = !b.auto;
                                say.call((if b.auto { format!("Auto on ({})", if b.plan_mode { "plan" } else { "improvise" }) } else { "Auto off".to_owned() }, false));
                            },
                            span { class: if now.auto { "cn-led on" } else { "cn-led" } }
                            "AUTO"
                        }
                        if now.auto && now.plan_mode && now.taken.any() {
                            button { class: "cn-follow", "data-console-press": "follow", onclick: move |_| { send.call(BuskPress::FollowPlan); say.call(("Following the plan again".to_owned(), false)); }, "FOLLOW PLAN" }
                        }
                    }
                }
                div { class: "cn-grid cn-main",
                    // the energy fader
                    div { class: "cn-energy s1",
                        div { class: "cn-ehead",
                            div { class: "cn-erow",
                                span { class: "cn-k", "Energy" }
                                if now.taken.energy { span { class: "cn-own you", "YOU" } } else { span { class: "cn-own" } }
                            }
                            div { class: "cn-erow",
                                span { class: "cn-stepnow", "data-console-step": "{steps.label(energy)}", {steps.label(energy)} }
                                span { class: "cn-num", {format!("{:02}", (energy * 100.0).round() as i32)} }
                            }
                        }
                        div { class: "cn-fader", "data-console-fader": "energy", role: "slider", aria_label: "Energy",
                            onpointerdown: move |event: PointerEvent| {
                                let y = event.client_coordinates().y;
                                ui.write().drag = Some(Drag { on: Dragged::Energy, from: shown_energy(&busk.peek()), at: y });
                            },
                            div { class: "cn-ftrack", onmounted: measure("energy", true),
                                span { class: "cn-fadezone", style: "height:{fade * 100.0}%;" }
                                span { class: "cn-slot" }
                                span { class: "cn-fill", style: "height:{energy * 100.0}%;" }
                                for i in 0..=20 {
                                    span { key: "t{i}", class: if i % 5 == 0 { "cn-tick" } else { "cn-tick minor" }, style: "top:{(1.0 - f64::from(i) / 20.0) * 100.0}%;" }
                                }
                                for (n , (name , at)) in steps.0.iter().cloned().enumerate() {
                                    span { key: "r{n}", class: "cn-tick r", style: "top:{(1.0 - at) * 100.0}%;" }
                                    span { class: if cur_step == Some(n) { "cn-sname cur" } else { "cn-sname" }, style: "top:{(1.0 - at) * 100.0}%;",
                                        if cur_step == Some(n) {
                                            span { class: "cn-sdot" }
                                        }
                                        "{name}"
                                    }
                                }
                                span { class: "cn-fadek", style: "top:{(1.0 - fade / 2.0) * 100.0}%;", "FADE" }
                                span { class: "cn-cap", style: "top:{(1.0 - energy) * 100.0}%;",
                                    span {} span {} span { class: "c" } span {} span {}
                                }
                            }
                            span { class: "cn-scale0", "0" }
                        }
                    }
                    div { class: "cn-right s24",
                        div { class: "cn-panel",
                            match state.panel {
                                None => rsx! { Tempo { busk: now.clone(), send, say, warn: warn.clone(), on_masters: move |()| ui.write().masters = true } },
                                Some(action) => rsx! {
                                    ActionPanel {
                                        action,
                                        busk: now.clone(),
                                        ui,
                                        send,
                                        say,
                                        palette: palettes[slot(action) as usize].clone(),
                                        next: next[slot(action) as usize].clone(),
                                        generic: resolutions[slot(action) as usize].name.clone(),
                                        all_hits: all_hits.clone(),
                                        steps: steps.clone(),
                                        on_stop: stop,
                                        on_enc: measure("enc", false),
                                    }
                                },
                            }
                        }
                        div { class: "cn-execs",
                            for action in Action::ALL {
                                {
                                    let running = action.running(&now);
                                    let latched = state.latch.contains(&action);
                                    let open = state.panel == Some(action);
                                    let nx = if running { action.playing(&now) } else { next[slot(action) as usize].as_ref().map(|t| t.item.name().to_owned()) };
                                    let nx = match action {
                                        Action::Groove => Some(format!("Ring {} beats", now.groove_beats)),
                                        Action::Hit if now.view == View::Blind => now.audition.as_ref().map(|i| i.name().to_owned()).or(nx),
                                        _ => nx,
                                    };
                                    let nx = model::sourced(&sources[slot(action) as usize], nx, running);
                                    let start = start.clone();
                                    rsx! {
                                        button { key: "{action.word()}",
                                            class: format!("cn-act {}{}{}", action.class(), if running { " active" } else { "" }, if latched { " latched" } else { "" }),
                                            "data-console-act": "{action.word()}",
                                            onpointerdown: move |_| {
                                                let running = action.running(&busk.peek());
                                                if ui.peek().latch.contains(&action) && running {
                                                    stop.call(action);
                                                    return;
                                                }
                                                if start(action) {
                                                    ui.write().held = Some(action);
                                                }
                                            },
                                            onpointerup: move |_| {
                                                if ui.peek().held == Some(action) {
                                                    ui.write().held = None;
                                                    if !ui.peek().latch.contains(&action) && action.running(&busk.peek()) {
                                                        stop.call(action);
                                                    }
                                                }
                                            },
                                            onpointerleave: move |_| {
                                                if ui.peek().held == Some(action) {
                                                    ui.write().held = None;
                                                    if !ui.peek().latch.contains(&action) && action.running(&busk.peek()) {
                                                        stop.call(action);
                                                    }
                                                }
                                            },
                                            span { class: "cn-ledbar",
                                                span { class: format!("cn-led{}{}", if running || latched { " on" } else { "" }, if latched && !running { " blink" } else { "" }) }
                                            }
                                            if latched {
                                                span { class: "cn-lt", "LATCH" }
                                            }
                                            span { class: if open { "cn-sel on" } else { "cn-sel" }, title: "{action.word()} controls (does not fire)", "data-console-sel": "{action.word()}",
                                                onpointerdown: move |event: PointerEvent| {
                                                    event.stop_propagation();
                                                    let open = ui.peek().panel == Some(action);
                                                    ui.write().panel = if open { None } else { Some(action) };
                                                },
                                                onpointerup: move |event: PointerEvent| event.stop_propagation(),
                                                Sliders { open }
                                            }
                                            span { class: "cn-lbl",
                                                // Two lines on a laptop's tall cell; on a phone's the
                                                // break is hidden and the space joins them (console.css).
                                                for (n , line) in action.label().split('\n').enumerate() {
                                                    if n > 0 { " " br {} }
                                                    "{line}"
                                                }
                                            }
                                            span { class: if open { "cn-nx hid" } else { "cn-nx" }, {nx.unwrap_or_default()} }
                                            span { class: "cn-bstrip" }
                                            if action == Action::Build {
                                                span { class: "cn-meter", style: "width:{now.build.as_ref().map_or(0.0, |b| b.strength) * 100.0}%;" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if state.masters {
                        Masters { busk: now.clone(), ui, send, say, arm, disarm, reset_fire, arming, on_track: measure("master", true) }
                    }
                }
                div { class: "cn-grid cn-holds",
                    for (n , hold) in Hold::ALL.into_iter().enumerate() {
                        {
                            let key = ["walk", "blue", "black"][n];
                            let fire = hold_fires[n];
                            let on = now.hold == Some(hold);
                            rsx! {
                                button { key: "{key}",
                                    class: format!("cn-hk {}{}{}", ["s12", "s3", "s4"][n], if on { " on" } else { "" }, if arming == Some(key) { " arming" } else { "" }),
                                    style: "--c:{hold_colour(hold)}; --hold:{HOLD_MS}ms;",
                                    "data-console-hold": "{hold_word(hold)}",
                                    // One word, for a selector (`look --press`).
                                    "data-console-hold-id": hold_word(hold).to_lowercase().replace(' ', "-"),
                                    onpointerdown: move |_| arm.call((key, HOLD_MS, fire)),
                                    onpointerup: move |_| disarm.call((key, Some(format!("Hold {} to fire it", hold_word(hold))))),
                                    onpointerleave: move |_| disarm.call((key, None)),
                                    span { class: if on { "cn-led on" } else { "cn-led" }, style: "--c:{hold_colour(hold)};" }
                                    "{hold_word(hold)}"
                                    span { class: "cn-arm" }
                                }
                            }
                        }
                    }
                }
                // Under the Look and Focus rows, wherever the stage leaves them.
                if state.focus_pop {
                    div { class: "cn-pop", style: "top:75px;", "data-console-pop": "focus",
                        for (n , each) in Focus::ALL.into_iter().enumerate() {
                            button { key: "{each.name()}", class: if each == focus { "cn-opt on" } else { "cn-opt" },
                                onclick: move |_| {
                                    change.call(Change::Focus(each.at()));
                                    say.call((format!("Focus {}", each.name()), false));
                                    if each != Focus::Lead {
                                        ui.write().focus_pop = false;
                                    }
                                },
                                span { class: "n", "{n + 1}" }
                                "{each.name()}"
                            }
                        }
                        div { class: "cn-where",
                            span { class: "cn-k", "Where is lead" }
                            div { class: "cn-pts",
                                for point in desk.points.clone() {
                                    {
                                        let on = leads.contains(&point);
                                        let next: Vec<String> = if on { leads.iter().filter(|p| **p != point).cloned().collect() } else { leads.iter().cloned().chain(std::iter::once(point.clone())).collect() };
                                        rsx! {
                                            button { key: "{point}", class: if on { "on" } else { "" }, onclick: move |_| change.call(Change::Leads(next.clone())), "{point}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div { class: "cn-footspace" }
            }
            if state.venue_pop {
                div { class: "cn-pop", style: "top:50px;", "data-console-pop": "venue",
                    div { class: "cn-sub", span { class: "cn-k", "Venues" } }
                    for (id, name, on) in venues.clone() {
                        button { key: "{id}", class: if on { "cn-opt on" } else { "cn-opt" }, "data-console-venue": id,
                            onclick: move |_| {
                                ui.write().venue_pop = false;
                                if !on {
                                    on_light.call(LightAsk::Venue(id.to_owned()));
                                }
                            },
                            "{name}"
                        }
                    }
                    if !shows.names.is_empty() {
                        div { class: "cn-sub", span { class: "cn-k", "Shows" } }
                        for name in shows.names.clone() {
                            button { key: "{name}", class: "cn-opt",
                                onclick: {
                                    let name = name.clone();
                                    move |_| {
                                        ui.write().venue_pop = false;
                                        if let Some(on_show) = on_show {
                                            on_show.call(IgnitionPress::Load(name.clone()));
                                        }
                                    }
                                },
                                "{name}"
                            }
                        }
                    }
                }
            }
            div { class: "cn-edge" }
        }
    }
}

/// The sliders key's icon: open, drawn dark on the action's colour.
#[component]
fn Sliders(open: bool) -> Element {
    let stroke = if open { "#000" } else { "#8d8b86" };
    let dot = if open { "var(--ac)" } else { "#111114" };
    rsx! {
        svg { view_box: "0 0 24 24", width: "16", height: "16", fill: "none", stroke: "{stroke}", stroke_width: "1.8", stroke_linecap: "round",
            path { d: "M4 7h10M18 7h2M4 17h4M12 17h8" }
            circle { cx: "16", cy: "7", r: "2", fill: "{dot}" }
            circle { cx: "10", cy: "17", r: "2", fill: "{dot}" }
        }
    }
}

/// An action's main control set to `v` (0 to 1).
fn main_set(action: Action, v: f32, mut ui: Signal<Ui>, send: Callback<BuskPress>) {
    match action {
        Action::Fill => ui.write().controls.fill_after = v,
        Action::Build => {
            ui.write().controls.build = v;
            send.call(BuskPress::BuildFader(v));
        }
        Action::Groove => send.call(BuskPress::GrooveBeats(ring_beats(v))),
        Action::Stop => ui.write().controls.settle = v,
        Action::Ending => {
            ui.write().controls.swell = v;
            send.call(BuskPress::Swell(v));
        }
        Action::Hit => {}
    }
}

/// The panel idle: the tempo (Tap, its beats following the meter), ½ ×2
/// Downbeat and the meter, Masters.
#[component]
fn Tempo(busk: Busk, send: Callback<BuskPress>, say: Callback<(String, bool)>, warn: String, on_masters: EventHandler<()>) -> Element {
    let mut tick = use_signal(now_ms);
    use_future(move || async move {
        loop {
            futures_timer::Delay::new(std::time::Duration::from_millis(50)).await;
            tick.set(now_ms());
        }
    });
    let at = tick();
    let beat_frac = ((at - busk.beat.unwrap_or(0.0)) / busk.beat_ms() * f64::from(busk.time.factor())).rem_euclid(1.0);
    let in_bar = beat_in_bar(&busk, at);
    let meter = meter_of(busk.beats_a_bar);
    let (name, groups) = METERS[meter];
    let shown_bpm = (busk.bpm * f64::from(busk.time.factor())).round();
    let mut count = 0usize;
    rsx! {
        div { class: "cn-pb", "data-console-panel": "tempo",
            button { class: if beat_frac < 0.1 { "cn-tap beat" } else { "cn-tap" }, "data-console-press": "tap",
                onpointerdown: move |_| send.call(BuskPress::Tap(now_ms())),
                span { class: "cn-k", "Tap" }
                span { class: "cn-bpm", "{shown_bpm}" small { "BPM" } }
                span { class: "cn-beats",
                    for (g , n) in groups.iter().enumerate() {
                        if g > 0 {
                            span { class: "gap" }
                        }
                        for _ in 0..*n {
                            {
                                let i = count;
                                count += 1;
                                rsx! { span { class: if i == in_bar { "on" } else { "" } } }
                            }
                        }
                    }
                }
            }
            div { class: "cn-feelrow",
                button { class: if busk.time == TimeScale::Half { "cn-fk on" } else { "cn-fk" }, title: "Half-time feel", "data-console-press": "half", onclick: move |_| send.call(BuskPress::Time(TimeScale::Half)), "½" }
                button { class: if busk.time == TimeScale::Double { "cn-fk on" } else { "cn-fk" }, title: "Double-time feel", "data-console-press": "double", onclick: move |_| send.call(BuskPress::Time(TimeScale::Double)), "×2" }
                button { class: "cn-fk dn", title: "Beat 1 is now; the tempo stays", "data-console-press": "downbeat",
                    onclick: move |_| {
                        send.call(BuskPress::Downbeat(now_ms()));
                        say.call(("Downbeat · beat 1 is now".to_owned(), false));
                    },
                    "DOWNBEAT"
                }
                button { class: "cn-fk", title: "Meter", "data-console-press": "meter",
                    onclick: move |_| {
                        let next = METERS[(meter + 1) % METERS.len()];
                        send.call(BuskPress::Meter(f64::from(next.1.iter().sum::<u8>())));
                        say.call((format!("Meter {}", next.0), false));
                    },
                    "{name}"
                }
            }
            button { class: "cn-mbtn", "data-console-press": "masters", onclick: move |_| on_masters.call(()),
                span { class: "cn-enc", span {} }
                "MASTERS"
                em { "{warn}" }
                span { class: "cn-chev", "›" }
            }
        }
    }
}

/// The opened action's controls, in its colour: its head (LED, name,
/// Latch, ✕); Hit's grid (Random and the hits, those out of the energy's
/// band dimmed); else the effect picker, the main control, the second.
#[component]
fn ActionPanel(
    action: Action,
    busk: Busk,
    ui: Signal<Ui>,
    send: Callback<BuskPress>,
    say: Callback<(String, bool)>,
    palette: Vec<Tagged>,
    next: Option<Tagged>,
    /// The generic action it plays from (`Generic Fill`); empty: the look's own.
    generic: String,
    all_hits: Vec<Tagged>,
    steps: Steps,
    on_stop: Callback<Action>,
    on_enc: EventHandler<MountedEvent>,
) -> Element {
    let mut ui = ui;
    let state = ui.read().clone();
    let n = slot(action);
    let latched = state.latch.contains(&action);
    let running = action.running(&busk);
    let pin = state.pins.get(&n).cloned();
    let controls = state.controls.clone();
    let body = match action {
        Action::Hit => {
            // In the band first, then the rest dimmed: as many as the grid holds.
            let in_band: Vec<&Tagged> = all_hits.iter().filter(|h| palette.iter().any(|p| p.item == h.item)).collect();
            let out: Vec<&Tagged> = all_hits.iter().filter(|h| !palette.iter().any(|p| p.item == h.item)).collect();
            let shown: Vec<(FxItem, bool)> = in_band.into_iter().map(|t| (t.item.clone(), true)).chain(out.into_iter().map(|t| (t.item.clone(), false))).take(10).collect();
            rsx! {
                div { class: "cn-hits",
                    button { class: if pin.is_none() { "rnd on" } else { "rnd" }, "data-console-hit": "",
                        onclick: move |_| { ui.write().pins.remove(&n); say.call(("Hit back to random".to_owned(), false)); },
                        "RANDOM"
                    }
                    for (item , inside) in shown {
                        {
                            let on = pin.as_ref() == Some(&item);
                            let name = item.name().to_owned();
                            rsx! {
                                button { key: "{name}", class: format!("{}{}", if inside { "" } else { "out" }, if on { " on" } else { "" }), "data-console-hit": "{name}",
                                    onclick: move |_| { ui.write().pins.insert(n, item.clone()); say.call((format!("Hit pinned to {}", item.name()), false)); },
                                    "{name}"
                                }
                            }
                        }
                    }
                }
            }
        }
        _ => {
            let shown = if running { action.playing(&busk) } else { pin.as_ref().map(|p| p.name().to_owned()).or_else(|| next.as_ref().map(|t| t.item.name().to_owned())) };
            let shown = match action {
                Action::Groove => Some("Freeze and ring".to_owned()),
                _ => shown,
            };
            let shown = match (shown, generic.is_empty()) {
                (Some(name), false) => Some(format!("{name} · {generic}")),
                (shown, _) => shown,
            };
            let (tag_class, tag) = tag_of(running, pin.is_some());
            let (label, value, reads): (&str, f32, String) = match action {
                Action::Fill => ("Energy after", controls.fill_after, steps.label(controls.fill_after)),
                Action::Build => {
                    let v = busk.build.as_ref().map_or(controls.build, |b| b.strength);
                    ("Strength", v, format!("{}%", (v * 100.0).round()))
                }
                Action::Groove => {
                    let v = ring_of(busk.groove_beats);
                    ("Ring", v, format!("{}%", (v * 100.0).round()))
                }
                Action::Stop => ("Settle level", controls.settle, format!("{}%", (controls.settle * 100.0).round())),
                _ => {
                    let v = busk.ending.as_ref().map_or(controls.swell, |e| e.strength);
                    ("Swell", v, format!("{}%", (v * 100.0).round()))
                }
            };
            let second: Option<(&str, Vec<&str>, String)> = match action {
                Action::Build => Some(("Bars", BARS.iter().map(|b| b.0).collect(), BARS.iter().find(|b| b.1 == busk.build_length).map_or("Ride", |b| b.0).to_owned())),
                Action::Groove => Some(("Settle", SETTLES.to_vec(), controls.groove_settle.to_owned())),
                Action::Stop => Some(("Drop", DROPS.to_vec(), controls.drop.to_owned())),
                Action::Ending => Some(("Crash", CRASH.to_vec(), if controls.crash { "On" } else { "Off" }.to_owned())),
                _ => None,
            };
            let step = {
                let palette = palette.clone();
                let shown_item = pin.clone().or_else(|| next.as_ref().map(|t| t.item.clone()));
                move |by: isize| {
                    match stepped(&palette, shown_item.as_ref(), by) {
                        Some(item) => {
                            ui.write().pins.insert(n, item);
                        }
                        None => say.call((format!("{}: no effects to pick here", action.word()), true)),
                    }
                }
            };
            let cols = second.as_ref().map(|s| seg_columns(s.1.len())).unwrap_or_default();
            let mut step_back = step.clone();
            let mut step = step;
            rsx! {
                div { class: "cn-picker",
                    button { "data-console-pick": "-1", onclick: move |_| step_back(-1), "‹" }
                    button { class: "cn-pname", title: "Tap for random", "data-console-pick": "0",
                        onclick: move |_| { ui.write().pins.remove(&n); },
                        span { class: "n", {shown.unwrap_or_else(|| if generic.is_empty() { "No effects on this desk".to_owned() } else { generic.clone() })} }
                        span { class: "cn-tag {tag_class}", "{tag}" }
                    }
                    button { "data-console-pick": "1", onclick: move |_| step(1), "›" }
                }
                div { class: "cn-encbar", "data-console-enc": "{label}", onmounted: move |e| on_enc.call(e),
                    onpointerdown: move |event: PointerEvent| {
                        let x = event.client_coordinates().x;
                        ui.write().drag = Some(Drag { on: Dragged::Main(n), from: value, at: -x });
                    },
                    span { class: "cn-bar", style: "width:{value * 100.0}%;" }
                    span { class: "cn-k", "{label}" }
                    b { "{reads}" }
                }
                if let Some((name, options, on)) = second {
                    div { class: "cn-seg", style: "{cols}",
                        span { class: "cn-k", "{name}" }
                        for option in options {
                            button { key: "{option}", class: if option == on { "on" } else { "" }, "data-console-second": "{option}",
                                onclick: move |_| match action {
                                    Action::Build => send.call(BuskPress::BuildLength(BARS.iter().find(|b| b.0 == option).and_then(|b| b.1))),
                                    Action::Ending => ui.write().controls.crash = option == "On",
                                    Action::Groove => {
                                        ui.write().controls.groove_settle = SETTLES.iter().copied().find(|s| *s == option).unwrap_or("Low");
                                        say.call(("Not yet: Stop Groove settles where the engine's ring ends (20%)".to_owned(), true));
                                    }
                                    _ => {
                                        ui.write().controls.drop = DROPS.iter().copied().find(|s| *s == option).unwrap_or("Snap");
                                        say.call(("Not yet: Stop always snaps".to_owned(), true));
                                    }
                                },
                                "{option}"
                            }
                        }
                    }
                }
            }
        }
    };
    rsx! {
        div { class: "cn-pb cn-pact {action.class()}", "data-console-panel": "{action.word()}",
            div { class: "cn-ahead",
                span { class: "cn-led on" }
                span { class: "cn-t", "{action.word()}" }
                button { class: if latched { "cn-latch on" } else { "cn-latch" }, "data-console-press": "latch",
                    onclick: move |_| {
                        let on = !ui.peek().latch.contains(&action);
                        if on {
                            ui.write().latch.push(action);
                        } else {
                            ui.write().latch.retain(|a| *a != action);
                            on_stop.call(action);
                        }
                    },
                    span { class: if latched { "cn-led on" } else { "cn-led" } }
                    "LATCH"
                }
                button { class: "cn-x", title: "Close", "data-console-press": "close", onclick: move |_| ui.write().panel = None, svg { view_box: "0 0 12 12", width: "11", height: "11", fill: "none", stroke: "currentColor", stroke_width: "1.5", stroke_linecap: "round", path { d: "M2.5 2.5 9.5 9.5M9.5 2.5 2.5 9.5" } } }
            }
            {body}
        }
    }
}

/// A second control's columns: its label, then its options.
fn seg_columns(options: usize) -> String {
    format!("grid-template-columns: {} repeat({options}, 1fr);", if options > 3 { "44px" } else { "88px" })
}

/// The masters page over the main area: four vertical faders, Song cues,
/// Auto mode, Reset (held), Done.
#[component]
fn Masters(
    busk: Busk,
    ui: Signal<Ui>,
    send: Callback<BuskPress>,
    say: Callback<(String, bool)>,
    arm: Callback<(&'static str, f64, Callback<()>)>,
    disarm: Callback<(&'static str, Option<String>)>,
    reset_fire: Callback<()>,
    arming: Option<&'static str>,
    on_track: EventHandler<MountedEvent>,
) -> Element {
    let mut ui = ui;
    let cues = busk.cues;
    rsx! {
        div { class: "cn-masters", "data-console-masters": "",
            div { class: "cn-mf",
                for (n , fader) in MasterFader::ALL.into_iter().enumerate() {
                    {
                        let (lo, hi, centre) = fader.range();
                        let value = fader.value(&busk);
                        let p = (value - lo) / (hi - lo);
                        let c = (centre - lo) / (hi - lo);
                        rsx! {
                            div { key: "{fader.name()}", class: "cn-mcol",
                                span { class: "cn-k", "{fader.name()}" }
                                div { class: "cn-mtrack", "data-console-master": "{fader.name()}",
                                    onmounted: move |e| if n == 0 { on_track.call(e) },
                                    onpointerdown: move |event: PointerEvent| {
                                        let y = event.client_coordinates().y;
                                        ui.write().drag = Some(Drag { on: Dragged::Master(n as u8), from: value, at: y });
                                    },
                                    div { class: "cn-in",
                                        span { class: "cn-slot", style: "top:0; bottom:0;" }
                                        span { class: "cn-ctr", style: "top:{(1.0 - c) * 100.0}%;" }
                                        span { class: "cn-cap", style: "top:{(1.0 - p) * 100.0}%;",
                                            span {} span { class: "c" } span {}
                                        }
                                    }
                                }
                                b { {fader.reads(value)} }
                            }
                        }
                    }
                }
            }
            div { class: "cn-mside",
                div { class: "cn-seg",
                    span { class: "cn-k", "Song cues" }
                    for each in launcher_model::busk::SongCues::ALL {
                        button { key: "{each.name()}", class: if cues == each { "on" } else { "" }, "data-console-cues": "{each.name()}",
                            onclick: move |_| {
                                send.call(BuskPress::SongCues(each));
                                say.call((match each {
                                    launcher_model::busk::SongCues::All => "Song cues: all play; the song takes each column back at its next cue".to_owned(),
                                    launcher_model::busk::SongCues::Hits => "Song cues: hits only; the busk keeps the rest".to_owned(),
                                    launcher_model::busk::SongCues::Off => "Song cues off: the busk keeps everything it holds".to_owned(),
                                }, false));
                            },
                            "{each.name()}"
                        }
                    }
                    button { class: "cn-back-song", "data-console-press": "back-to-song", title: "Let go of everything: the song's lighting plays",
                        onclick: move |_| {
                            send.call(BuskPress::BackToSong);
                            say.call(("Back to the song's lighting".to_owned(), false));
                        },
                        "Back to song"
                    }
                }
                div { class: "cn-seg",
                    span { class: "cn-k", "Auto mode" }
                    button { class: if busk.plan_mode { "on" } else { "" }, onclick: move |_| if !busk.plan_mode { send.call(BuskPress::PlanMode) }, "Plan" }
                    button { class: if busk.plan_mode { "" } else { "on" }, onclick: move |_| if busk.plan_mode { send.call(BuskPress::PlanMode) }, "Improvise" }
                }
                button { class: if arming == Some("reset") { "cn-key cn-rst arming" } else { "cn-key cn-rst" }, style: "--hold:{RESET_MS}ms;", "data-console-press": "reset",
                    onpointerdown: move |_| arm.call(("reset", RESET_MS, reset_fire)),
                    onpointerup: move |_| disarm.call(("reset", Some("Hold Reset to put every master back".to_owned()))),
                    onpointerleave: move |_| disarm.call(("reset", None)),
                    "RESET"
                    span { class: "cn-arm" }
                }
                button { class: "cn-key cn-done", "data-console-press": "done", onclick: move |_| ui.write().masters = false, "DONE" }
            }
        }
    }
}
