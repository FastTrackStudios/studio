//! Ignition's main busk page, everything a full show needs, top to bottom
//! on a phone under the stage's feed: the look and GO MODE; BACK, GO and
//! AUTO; the ENERGY fader (the look's own steps along it); the FOCUS fader
//! (Dark to All) and the lead points; the action block (HIT, BUILD, FILL,
//! STOP, STOP GROOVE, ENDING); the colour preset and the tempo; the holds;
//! the masters. And what every Ignition tab shares: the feed's
//! Live · Queued · Blind switch and the status bar saying when the room
//! isn't seeing what's being edited.
//!
//! An action pad acts while held and ends on letting go, with a finger or
//! a mouse; slid up past the lock mark it LOCKS and goes on with the
//! pointer up (`launcher_model::gesture`). While one is on, held or
//! locked, its controls take the action block's place (the dock) until
//! LET GO, which ends it as letting go of the pad would. The pointer is
//! followed on the whole block, so a press slid off its pad still locks.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, CROSSFADES, Change, Focus, Hold, Master, TimeScale, View};
use launcher_model::console::{BADGE_HOLD_MS, badge, badge_held};
use launcher_model::desk::PhoneDesk;
use launcher_model::gesture::{Dock, Gesture, Release};
use launcher_model::live_fx::{FxKind, LENGTHS, LightAsk, Tagged, next_fx};
use launcher_model::navigation::Tab;

use crate::icons::{I, Icon};

/// The busk, shared by Ignition's tabs (and read by the app's clock);
/// none: a page's own.
#[derive(Clone, Copy)]
pub struct BuskShared(pub Signal<Busk>);

/// The shared busk, else this component's own.
pub fn use_busk() -> Signal<Busk> {
    let own = use_signal(Busk::default);
    try_use_context::<BuskShared>().map_or(own, |shared| shared.0)
}

/// Presses go to a busk on another machine (`ignition-link`): given, the
/// pages press nothing here and the shared busk is the copy that machine
/// sends back.
#[derive(Clone, Copy)]
pub struct RemoteBusk(pub Callback<BuskPress>);

/// The link to the busk's machine as the Console's chip shows it: its
/// words, its dot (green, amber, red, grey), and what a press on it does
/// (the phone's connect sheet); none: the busk is this machine's own.
#[derive(Clone, Copy)]
pub struct LinkChip(pub Signal<Option<(String, String)>>, pub Option<Callback<()>>);

// layout:allow(static) the busk machine's clock less this one's, set by the app's link (one clock per process)
static CLOCK_OFFSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Put the busk's clock `offset` ms from this machine's: a controller's,
/// so the times in its presses and what it draws are the busk machine's.
pub fn set_clock_offset(offset: f64) {
    CLOCK_OFFSET.store(offset.to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// Milliseconds on the clock the busk and the app share (the busk
/// machine's, on a controller: [`set_clock_offset`]).
#[must_use]
pub fn now_ms() -> f64 {
    let here = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64() * 1000.0);
    here + f64::from_bits(CLOCK_OFFSET.load(std::sync::atomic::Ordering::Relaxed))
}

/// A number 0 to 1 that differs press to press.
fn roll() -> f64 {
    let nanos = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
    f64::from(nanos.wrapping_mul(2_654_435_761) % 10_000) / 10_000.0
}

/// A press on the busk, what it asks handed to the app.
#[must_use]
pub fn use_send(on_light: Callback<LightAsk>) -> Callback<BuskPress> {
    let busk = use_busk();
    let remote = try_use_context::<RemoteBusk>();
    use_callback(move |press: BuskPress| {
        if let Some(RemoteBusk(remote)) = remote {
            remote.call(press);
            return;
        }
        let mut busk = busk;
        let drives = busk.write().press(press);
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    })
}

/// A state change, landing as GO MODE says.
fn change(send: Callback<BuskPress>, change: Change) {
    send.call(BuskPress::Change { change, at: now_ms() });
}

/// What waits for GO, on Ignition's tabs: "n changes waiting", Discard
/// and GO; nothing while none wait. With `badge` (the stage's feed hidden,
/// so its badge with it) the Live · Queued · Blind badge sits here instead,
/// the one place the view is shown.
#[component]
pub fn StatusBar(on_light: Callback<LightAsk>, badge: bool) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    let now = busk.read();
    let count = now.pending.count();
    if count == 0 && !badge {
        return rsx! {};
    }
    let words = match count {
        0 => String::new(),
        1 => "1 change waiting".to_owned(),
        n => format!("{n} changes waiting"),
    };
    rsx! {
        div { class: "lv-status v{now.view.name().to_lowercase()}", "data-live-status": "{words}",
            if badge {
                ViewBadge { on_light }
            }
            span { class: "lv-status-words", "{words}" }
            if count > 0 {
                button { class: "lv-status-btn", "data-live-press": "discard", onclick: move |_| send.call(BuskPress::ClearPending), "Discard" }
                button { class: "lv-status-btn go", "data-live-press": "status-go", onclick: move |_| send.call(BuskPress::Go), "GO" }
            }
        }
    }
}

/// The one Live · Queued · Blind badge (docs/ignition/concepts.md), as the
/// Console draws it: held [`BADGE_HOLD_MS`] it moves on, Live → Queued →
/// Blind → Live, with when state presses land
/// ([`launcher_model::console::badge_held`]); let go sooner, a hint. Global
/// across the Ignition tabs.
#[component]
pub fn ViewBadge(on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    // The press holding it, counted so a later press cancels an earlier
    // one's fire; and the hint a tap leaves, counted the same way.
    let mut holding = use_signal(|| None::<u64>);
    let mut hint = use_signal(|| None::<u64>);
    let mut count = use_signal(|| 0_u64);
    let view = busk.read().view;
    let mut let_go = move |hinted: bool| {
        if holding.take().is_some() && hinted {
            let n = *count.peek() + 1;
            count.set(n);
            hint.set(Some(n));
            spawn(async move {
                futures_timer::Delay::new(std::time::Duration::from_millis(HINT_MS)).await;
                if *hint.peek() == Some(n) {
                    hint.set(None);
                }
            });
        }
    };
    rsx! {
        button { class: "lv-vbadge v{view.name().to_lowercase()}", "data-live-press": "badge", "data-live-badge": "{view.name()}",
            title: "Hold to change: Live → Queued → Blind",
            onclick: move |event| event.stop_propagation(),
            onpointerdown: move |event| {
                event.stop_propagation();
                let n = *count.peek() + 1;
                count.set(n);
                holding.set(Some(n));
                hint.set(None);
                spawn(async move {
                    futures_timer::Delay::new(std::time::Duration::from_millis(BADGE_HOLD_MS as u64)).await;
                    if *holding.peek() == Some(n) {
                        holding.set(None);
                        // Read first: the presses write the busk.
                        let view = busk.peek().view;
                        for press in badge_held(view) {
                            send.call(press);
                        }
                    }
                });
            },
            onpointerup: move |event| {
                event.stop_propagation();
                let_go(true);
            },
            onpointerleave: move |_| let_go(false),
            span { class: "lv-led" }
            span { {badge(view)} }
            if hint().is_some() {
                span { class: "lv-vbadge-hint", "data-live-hint": "badge", "Hold to change" }
            }
        }
    }
}

/// How long a tap's hint stays, ms.
const HINT_MS: u64 = 1800;

/// The main busk page: rows 2 to 9 of the owner's layout (the feed is the
/// page's).
#[component]
pub fn MainBusk(desk: PhoneDesk, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    let now = busk.read().clone();
    let look = now.look.as_deref().and_then(|name| desk.look_named(name)).cloned();
    let marks: Vec<(f32, String)> = match &look {
        Some(look) if !look.steps.is_empty() => look.steps.iter().map(|step| (step.at, step.name.clone())).collect(),
        _ => launcher_model::looks::evenly(&desk.levels()).into_iter().map(|step| (step.at, step.name)).collect(),
    };
    // The fader is also the intensity: below the look's first step, `Glow 45%`.
    let energy_reads = look.as_ref().map(|look| look.label(now.energy)).filter(|reads| !reads.is_empty());
    let foci: Vec<(f32, String)> = Focus::ALL.iter().map(|f| (f.at(), f.name().to_owned())).collect();
    let look_name = now.pending.look.clone().unwrap_or(now.look.clone()).unwrap_or_else(|| "No look".to_owned());
    let auto_next = (now.auto && !now.plan_mode).then(|| now.planner.next.as_ref().map(|(look, _)| look.clone())).flatten();
    // AUTO's Plan mode, where the song's session has a plan or cues.
    let has_plan = !desk.plan.is_empty() || !desk.cues.is_empty();
    let marks_count = |look: &launcher_model::looks::PhoneLook| look.steps.len();
    rsx! {
        div { class: "lv", "data-live-main": "",
            div { class: "lv-row",
                button { class: "lv-lookchip", "data-queued": if now.pending.look.is_some() { "true" } else { "false" }, "data-live-look": "{look_name}",
                    onclick: move |_| on_light.call(LightAsk::Open(Tab::Looks)),
                    span { class: "lv-lookchip-label", "Look" }
                    span { class: "lv-pick-name", "{look_name}" }
                    if let Some(look) = &look {
                        span { class: "lv-lookchip-steps", "{marks_count(look)} steps" }
                    }
                    Icon { name: I::ChevRight, size: 16 }
                }
                button { class: "lv-auto", "aria-pressed": if now.auto { "true" } else { "false" }, "data-busk-press": "auto", onclick: move |_| send.call(BuskPress::Auto), "Auto" }
                if has_plan {
                    button { class: "lv-auto", title: "AUTO plays the song's plan", "aria-pressed": if now.plan_mode { "true" } else { "false" }, "data-busk-press": "plan-mode",
                        onclick: move |_| send.call(BuskPress::PlanMode), "Plan"
                    }
                    if now.plan_mode && now.auto {
                        button { class: "lv-reroll", title: "What you took goes back to the plan", "data-busk-press": "follow-plan", onclick: move |_| send.call(BuskPress::FollowPlan), "Follow plan" }
                    }
                }
            }
            div { class: "lv-row",
                button { class: "lv-back", disabled: now.history.is_empty(), "data-live-press": "back", onclick: move |_| change(send, Change::Back),
                    Icon { name: I::Undo, size: 18 }
                    "Back"
                }
                if auto_next.is_some() && now.pending.is_empty() {
                    button { class: "lv-gobtn auto", "data-live-press": "auto-go", onclick: move |_| on_light.call(LightAsk::AutoGo),
                        span { class: "lv-go-word", "GO" }
                        span { class: "lv-go-next", "Auto: next → {auto_next.clone().unwrap_or_default()}" }
                    }
                    button { class: "lv-reroll", "data-live-press": "reroll", onclick: move |_| on_light.call(LightAsk::Reroll), "New pick" }
                } else {
                    button { class: "lv-gobtn", disabled: now.pending.is_empty(), "data-live-press": "go", "data-live-pending": "{now.pending.count()}",
                        onclick: move |_| send.call(BuskPress::Go),
                        span { class: "lv-go-word", "GO" }
                        if !now.pending.is_empty() {
                            span { class: "lv-go-count", "{now.pending.count()}" }
                        }
                    }
                }
            }
            Fader { label: "Energy", value: now.energy, queued: now.pending.energy, marks, reading: energy_reads, set: move |v| change(send, Change::Energy(v)) }
            div { class: "lv-focus-row",
                Fader { label: "Focus", value: now.focus, queued: now.pending.focus, marks: foci, set: move |v| change(send, Change::Focus(v)) }
                LeadPicker { points: desk.points.clone(), leads: now.pending.leads.clone().unwrap_or(now.leads.clone()), queued: now.pending.leads.is_some(), send }
            }
            ActionBlock { desk: desk.clone(), on_light }
            div { class: "lv-row",
                PresetRow { presets: desk.presets.clone(), busk: now.clone(), send, on_light }
                Tempo { busk: now.clone(), send }
            }
            div { class: "lv-row lv-holds",
                for (n , hold) in Hold::ALL.into_iter().enumerate() {
                    button { key: "{hold.name()}", class: "bk-out h{n}", "aria-pressed": if now.hold == Some(hold) { "true" } else { "false" }, "data-busk-hold": "{hold.name()}",
                        onclick: move |_| send.call(BuskPress::Hold(hold)),
                        span { class: "bk-dot" }
                        "{hold.name()}"
                    }
                }
                button { class: "lv-talk", "aria-pressed": if now.talking { "true" } else { "false" }, "data-busk-press": "talking", onclick: move |_| send.call(BuskPress::Talking),
                    Icon { name: I::Mic, size: 16 }
                    "Talking"
                }
            }
            MastersStrip { busk: now.clone(), send }
        }
    }
}

/// How many places a fader has under a thumb.
const PLACES: u16 = 20;

/// A fader across the page, 0 to 1: its marks named along it, the value
/// lit, a value waiting (GO MODE) ringed, what it reads (`Glow 45%`) by
/// its label. Pressed or dragged across.
/// How far a fader's mark at `at` (0 to 1) is shifted from its point, % of
/// its own width: centred on it, but an end's kept inside the track (the
/// first mark at the left edge ran past it and over the fader's name).
fn mark_shift(at: f32) -> i32 {
    if at < 0.08 {
        0
    } else if at > 0.92 {
        -100
    } else {
        -50
    }
}

#[component]
fn Fader(label: &'static str, value: f32, queued: Option<f32>, marks: Vec<(f32, String)>, set: EventHandler<f32>, #[props(default)] reading: Option<String>) -> Element {
    let named = reading.as_ref().map_or_else(|| label.to_owned(), |reads| format!("{label} · {reads}"));
    let mut dragging = use_signal(|| false);
    let fill = (value.clamp(0.0, 1.0) * 100.0).round();
    rsx! {
        div { class: "lv-fader", "data-live-fader": "{label}", "data-value": "{fill}",
            onpointerup: move |_| dragging.set(false),
            onpointerleave: move |_| dragging.set(false),
            div { class: "lv-fader-track",
                span { class: "lv-fader-fill", style: "width:{fill}%;" }
                if let Some(waiting) = queued {
                    span { class: "lv-fader-queued", style: "left:{(waiting.clamp(0.0, 1.0) * 100.0).round()}%;" }
                }
                span { class: "lv-fader-thumb", style: "left:{fill}%;" }
                div { class: "lv-fader-hits",
                    for n in 0..=PLACES {
                        span { key: "{n}", class: "lv-fader-hit",
                            onpointerdown: move |event: PointerEvent| {
                                event.stop_propagation();
                                dragging.set(true);
                                set.call(f32::from(n) / f32::from(PLACES));
                            },
                            onpointerenter: move |_| if dragging() { set.call(f32::from(n) / f32::from(PLACES)) },
                        }
                    }
                }
            }
            div { class: "lv-fader-marks",
                span { class: "lv-fader-label", "data-live-reading": reading.clone().unwrap_or_default(), "{named}" }
                for (at , name) in marks {
                    span { key: "{name}", class: if (at - value).abs() < 0.13 { "lv-mark on" } else { "lv-mark" }, style: "left:{(at * 100.0).round()}%; transform:translateX({mark_shift(at)}%);", "{name}" }
                }
            }
        }
    }
}

/// Where lead is: the venue's points, one or several.
#[component]
fn LeadPicker(points: Vec<String>, leads: Vec<String>, queued: bool, send: Callback<BuskPress>) -> Element {
    let mut open = use_signal(|| false);
    let words = match leads.as_slice() {
        [] => "Lead".to_owned(),
        [one] => one.clone(),
        [one, rest @ ..] => format!("{one} +{}", rest.len()),
    };
    rsx! {
        div { class: "lv-picker lead",
            button { class: "lv-lead", disabled: points.is_empty(), "data-queued": if queued { "true" } else { "false" }, "data-live-leads": "{leads.len()}", onclick: move |_| open.set(!open()),
                Icon { name: I::Mappin, size: 16 }
                span { class: "lv-pick-name", "{words}" }
            }
            if open() {
                div { class: "lv-menu right",
                    for point in points.clone() {
                        {
                            let on = leads.contains(&point);
                            let next: Vec<String> = if on { leads.iter().filter(|p| **p != point).cloned().collect() } else { leads.iter().cloned().chain(std::iter::once(point.clone())).collect() };
                            rsx! {
                                button { key: "{point}", class: if on { "lv-menu-i on" } else { "lv-menu-i" },
                                    onclick: move |_| change(send, Change::Leads(next.clone())),
                                    if on { Icon { name: I::Check, size: 14 } }
                                    "{point}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The colour preset now, its colour and the next as swatches (the chip
/// opens Colour Presets), and NEXT.
#[component]
fn PresetRow(presets: Vec<launcher_model::desk::ColourPreset>, busk: Busk, send: Callback<BuskPress>, on_light: Callback<LightAsk>) -> Element {
    let at = busk.pending.preset.unwrap_or(busk.preset);
    let preset = presets.get(at).cloned();
    let name = preset.as_ref().map_or_else(|| "No preset".to_owned(), |p| p.name.clone());
    let swatch = |n: usize| preset.as_ref().filter(|p| !p.colours.is_empty()).map(|p| p.colours[n % p.colours.len()].1.clone());
    let (now_colour, next_colour) = (swatch(busk.colour), swatch(busk.colour + 1 + busk.pending.next_colours));
    rsx! {
        div { class: "lv-preset-row",
            button { class: "lv-preset", "data-queued": if busk.pending.preset.is_some() { "true" } else { "false" }, "data-live-preset": "{name}",
                onclick: move |_| on_light.call(LightAsk::Open(Tab::LightColours)),
                span { class: "lv-swatch", style: "background:{now_colour.clone().unwrap_or_else(|| \"#26262c\".to_owned())};" }
                span { class: "lv-swatch next", style: "background:{next_colour.clone().unwrap_or_else(|| \"#26262c\".to_owned())};" }
                span { class: "lv-pick-name", "{name}" }
            }
            button { class: "lv-next", disabled: presets.is_empty(), "data-queued": if busk.pending.next_colours > 0 { "true" } else { "false" }, "data-live-press": "next-colour",
                onclick: move |_| change(send, Change::NextColour),
                "Next"
            }
        }
    }
}

/// The tempo: BPM, TAP, half and double time.
#[component]
fn Tempo(busk: Busk, send: Callback<BuskPress>) -> Element {
    rsx! {
        div { class: "lv-tempo",
            button { class: "lv-tap", "data-busk-press": "tap", onclick: move |_| send.call(BuskPress::Tap(now_ms())),
                span { class: "lv-bpm", "{busk.bpm.round()}" }
                span { class: "lv-tap-word", "Tap" }
            }
            button { class: "lv-time", "aria-pressed": if busk.time == TimeScale::Half { "true" } else { "false" }, "data-live-press": "half-time", onclick: move |_| send.call(BuskPress::Time(TimeScale::Half)), "½" }
            button { class: "lv-time", "aria-pressed": if busk.time == TimeScale::Double { "true" } else { "false" }, "data-live-press": "double-time", onclick: move |_| send.call(BuskPress::Time(TimeScale::Double)), "×2" }
        }
    }
}

/// The masters strip for a page of its own (Macros).
#[component]
pub fn MastersRow(on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    let now = busk.read().clone();
    rsx! { MastersStrip { busk: now, send } }
}

/// The masters: collapsed to their values; a tap opens the four faders.
#[component]
fn MastersStrip(busk: Busk, send: Callback<BuskPress>) -> Element {
    let mut open = use_signal(|| false);
    let m = busk.masters;
    let pct = |v: f32| (v * 100.0).round();
    let xf = busk.crossfade.name();
    rsx! {
        div { class: "lv-masters", "data-live-masters": if open() { "open" } else { "closed" },
            button { class: "lv-masters-strip", onclick: move |_| open.set(!open()),
                span { "INT " b { "{pct(m.intensity)}" } }
                span { "SIZE " b { "{pct(m.fx_size)}" } }
                span { "SPD " b { "{m.fx_speed:.2}×" } }
                span { "XF " b { "{xf}" } }
                Icon { name: if open() { I::ChevDown } else { I::Sliders }, size: 16 }
            }
            if open() {
                Fader { label: "Intensity", value: m.intensity, queued: None, marks: vec![], set: move |v| send.call(BuskPress::Master(Master::Intensity, v)) }
                Fader { label: "FX size", value: m.fx_size, queued: None, marks: vec![], set: move |v| send.call(BuskPress::Master(Master::FxSize, v)) }
                Fader { label: "FX speed", value: (m.fx_speed.log2() + 2.0) / 4.0, queued: None, marks: vec![(0.0, "¼".to_owned()), (0.5, "1×".to_owned()), (1.0, "4×".to_owned())],
                    set: move |v: f32| send.call(BuskPress::Master(Master::FxSpeed, 2f32.powf(v * 4.0 - 2.0))) }
                div { class: "lv-xfades", "data-live-crossfade": "{xf}",
                    span { class: "lv-lengths-label", "Crossfade" }
                    for each in CROSSFADES {
                        button { key: "{each.name()}", class: "lv-len", "aria-pressed": if each == busk.crossfade { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::Crossfade(each)), "{each.name()}" }
                    }
                }
            }
        }
    }
}

/// The pads, in their grid's order.
const PADS: [(Dock, &str); 6] = [(Dock::Hit, "HIT"), (Dock::Build, "BUILD"), (Dock::Fill, "FILL"), (Dock::Stop, "STOP"), (Dock::Groove, "GROOVE"), (Dock::Ending, "ENDING")];

/// The rings STOP GROOVE can have, beats.
const RINGS: [(f64, &str); 3] = [(1.0, "Short"), (2.0, "Ring"), (4.0, "Long")];

/// A press on a pad, its pointer and where it is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Press {
    dock: Dock,
    gesture: Gesture,
    pointer: i32,
    y: f64,
}

/// The dock a busk's own state has (a build running on its own, the
/// ending let go and finishing).
fn running_dock(busk: &Busk) -> Option<Dock> {
    if busk.ending_on() {
        Some(Dock::Ending)
    } else if busk.build.is_some() {
        Some(Dock::Build)
    } else if busk.fill.is_some() {
        Some(Dock::Fill)
    } else if busk.groove.is_some() {
        Some(Dock::Groove)
    } else if busk.stop.is_some() {
        Some(Dock::Stop)
    } else {
        busk.hit.is_some().then_some(Dock::Hit)
    }
}

/// The next of `palette` for the busk's hits (`big`: the big likelier),
/// with its tags.
fn next_hit(busk: &Busk, palette: &[Tagged], big: bool) -> Option<Tagged> {
    let item = busk.hits.next(palette, now_ms(), roll(), big)?;
    palette.iter().find(|each| each.item == item).cloned()
}

/// What each pad fires next (`live_fx::next_fx`), shown on it.
#[derive(Debug, Clone, PartialEq, Default)]
struct Next {
    hit: Option<Tagged>,
    final_hit: Option<Tagged>,
    build: Option<Tagged>,
    fill: Option<Tagged>,
    stop: Option<Tagged>,
    swell: Option<Tagged>,
}

impl Next {
    /// The name a pad shows: its next FX.
    fn of(&self, pad: Dock) -> Option<String> {
        let one = match pad {
            Dock::Hit => &self.hit,
            Dock::Build => &self.build,
            Dock::Fill => &self.fill,
            Dock::Stop => &self.stop,
            Dock::Ending => &self.final_hit,
            Dock::Groove => &None,
        };
        one.as_ref().map(|t| t.item.name().to_owned())
    }
}

/// The action block: six pads, or the dock of the one on.
#[component]
pub fn ActionBlock(desk: PhoneDesk, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let send = use_send(on_light);
    let mut pressing = use_signal(|| None::<Press>);
    let now = busk.read().clone();
    let look = now.look.clone();
    // A library look's palettes pick by the energy now (its band).
    let choices = |kind: FxKind| desk.choices_at(kind, look.as_deref(), now.energy);
    let (hits, finals, builds, fills, stops, swells) = (choices(FxKind::Hit), choices(FxKind::Final), choices(FxKind::Build), choices(FxKind::Fill), choices(FxKind::Stop), choices(FxKind::Swell));
    let finals_or_hits = if finals.is_empty() { hits.clone() } else { finals.clone() };
    // What each pad fires next, shown on it: a press fires exactly that.
    let shown = now_ms();
    let next = Next {
        hit: next_fx(&now, if now.ending_on() { FxKind::Final } else { FxKind::Hit }, if now.ending_on() { &finals_or_hits } else { &hits }, shown),
        final_hit: next_fx(&now, FxKind::Final, &finals_or_hits, shown),
        build: next_fx(&now, FxKind::Build, &builds, shown),
        fill: next_fx(&now, FxKind::Fill, &fills, shown),
        stop: next_fx(&now, FxKind::Stop, &stops, shown),
        swell: next_fx(&now, FxKind::Swell, &swells, shown),
    };
    // What a pad plays: the next shown on it. In BLIND a hit auditions.
    let start = {
        let (hits, finals_or_hits, next) = (hits.clone(), finals_or_hits.clone(), next.clone());
        move |dock: Dock, busk: &Busk, at: f64| -> Option<BuskPress> {
            match dock {
                Dock::Hit if busk.view == View::Blind => Some(BuskPress::Audition { palette: if busk.ending_on() { finals_or_hits.clone() } else { hits.clone() } }),
                Dock::Hit => next.hit.clone().map(|item| BuskPress::Hit { item: Some(item), at }),
                Dock::Build => next.build.clone().map(|item| BuskPress::Build { item: item.item, at }),
                Dock::Fill => next.fill.clone().map(|item| BuskPress::Fill(Some(item.item))),
                Dock::Stop => next.stop.clone().map(|item| BuskPress::Stop { item: Some(item), at }),
                Dock::Groove => Some(BuskPress::Groove { down: true, at }),
                Dock::Ending => Some(BuskPress::EndingDown { swell: next.swell.clone().map(|t| t.item), final_hit: next.final_hit.clone(), at }),
            }
        }
    };
    let finals_for_end = finals_or_hits.clone();
    let finish = use_callback(move |(dock, tap): (Dock, bool)| {
        let at = now_ms();
        let now = busk.peek().clone();
        let press = match dock {
            Dock::Hit if now.view == View::Blind => None,
            Dock::Hit => Some(BuskPress::Hit { item: None, at }),
            // Tapped with a length set, a build runs to full on its own.
            Dock::Build if tap && now.build.as_ref().is_some_and(|b| b.running()) => None,
            Dock::Build => Some(BuskPress::BuildEnd),
            Dock::Fill => Some(BuskPress::Fill(None)),
            Dock::Stop => Some(BuskPress::Stop { item: None, at }),
            Dock::Groove => Some(BuskPress::Groove { down: false, at }),
            Dock::Ending => Some(BuskPress::EndingUp { final_hit: next_hit(&now, &finals_for_end, true), at }),
        };
        if let Some(press) = press {
            send.call(press);
        }
    });
    // The pointer followed on the whole block: slid past the mark, the pad
    // locks when let go; let go anywhere, it ends (or was a tap).
    let let_go = move |pointer: i32| {
        let mut pressing = pressing;
        let Some(held) = *pressing.peek() else { return };
        if held.pointer != pointer || held.gesture.locked() {
            return;
        }
        match held.gesture.up(now_ms()) {
            Release::Lock => pressing.set(Some(Press { gesture: Gesture::Locked, ..held })),
            release => {
                pressing.set(None);
                finish.call((held.dock, release == Release::Tap));
            }
        }
    };
    let held = pressing();
    let dock = held.map(|p| p.dock).or_else(|| running_dock(&now));
    let empty = |dock: Dock| match dock {
        Dock::Hit => hits.is_empty() && finals.is_empty(),
        Dock::Build => builds.is_empty(),
        Dock::Fill => fills.is_empty(),
        Dock::Stop => stops.is_empty(),
        Dock::Groove | Dock::Ending => false,
    };
    let toward = held.map_or(0.0, |press| press.gesture.toward_lock(press.y));
    rsx! {
        div { class: "lv-actions", "data-live-actions": "",
            onpointermove: move |event: PointerEvent| {
                let now = *pressing.peek();
                if let Some(held) = now
                    && held.pointer == event.pointer_id()
                    && !held.gesture.locked()
                {
                    let y = event.client_coordinates().y;
                    pressing.set(Some(Press { gesture: held.gesture.moved(y), y, ..held }));
                }
            },
            onpointerup: move |event: PointerEvent| let_go(event.pointer_id()),
            onpointerleave: move |event: PointerEvent| let_go(event.pointer_id()),
            // The lock mark, over the block while a pad is held.
            if held.is_some_and(|p| !p.gesture.locked()) {
                div { class: if toward >= 1.0 { "lv-lockmark armed" } else { "lv-lockmark" }, "data-live-lock": "{(toward * 100.0).round()}",
                    span { class: "lv-lockmark-fill", style: "width:{(toward * 100.0).round()}%;" }
                    Icon { name: I::Pin, size: 14 }
                    if toward >= 1.0 { "Let go to lock" } else { "Slide up to lock" }
                }
            }
            match dock {
                // Held or locked, the dock takes the block's place; the
                // holding pointer is still followed on the block.
                Some(dock) => rsx! {
                    DockPanel { dock, locked: held.is_some_and(|p| p.gesture.locked()), levels: desk.levels(), busk: now.clone(), send, hits: hits.clone(), finals: finals.clone(),
                        on_let_go: move |()| {
                            pressing.set(None);
                            finish.call((dock, false));
                        },
                    }
                },
                None => rsx! {
                    div { class: "lv-pads",
                        for (pad , word) in PADS {
                            button { key: "{word}", class: "lv-pad p{pad as u8}",
                                "aria-pressed": if dock == Some(pad) { "true" } else { "false" },
                                "data-live-pad": "{word}",
                                disabled: empty(pad),
                                onpointerdown: {
                                    let start = start.clone();
                                    move |event: PointerEvent| {
                                        if pressing.peek().is_some() {
                                            return;
                                        }
                                        let at = now_ms();
                                        let y = event.client_coordinates().y;
                                        // The read ends before the press writes the busk
                                        // (held in an `if let`, it panicked: the phone's crash).
                                        let press = start(pad, &busk.peek(), at);
                                        if let Some(press) = press {
                                            pressing.set(Some(Press { dock: pad, gesture: Gesture::down(y, at), pointer: event.pointer_id(), y }));
                                            send.call(press);
                                        }
                                    }
                                },
                                span { class: "lv-pad-word", "{word}" }
                                if pad == Dock::Hit && now.view == View::Blind {
                                    span { class: "lv-pad-sub", {now.audition.as_ref().map_or_else(|| "Audition".to_owned(), |item| item.name().to_owned())} }
                                } else if let Some(fx) = next.of(pad) {
                                    span { class: "lv-pad-sub", "data-live-next": "{fx}", "{fx}" }
                                }
                                if pad == Dock::Build {
                                    span { class: "lv-pad-meter", span { class: "lv-pad-meter-fill", style: "width:{(now.build.as_ref().map_or(0.0, |b| b.strength) * 100.0).round()}%;" } }
                                }
                            }
                        }
                    }
                },
            }
        }
    }
}

/// A held or locked pad's controls, in the action block's place.
#[component]
fn DockPanel(dock: Dock, locked: bool, levels: Vec<String>, busk: Busk, send: Callback<BuskPress>, hits: Vec<Tagged>, finals: Vec<Tagged>, on_let_go: EventHandler<()>) -> Element {
    let crash_palette = if finals.is_empty() { hits.clone() } else { finals.clone() };
    let (crash_busk, hit_busk) = (busk.clone(), busk.clone());
    let crash = use_callback(move |()| next_hit(&crash_busk, &crash_palette, true).map(|item| BuskPress::Hit { item: Some(item), at: now_ms() }));
    let hit = use_callback(move |()| next_hit(&hit_busk, &hits, false).map(|item| BuskPress::Hit { item: Some(item), at: now_ms() }));
    let up = use_callback(move |()| Some(BuskPress::Hit { item: None, at: now_ms() }));
    let marks: Vec<(f32, String)> = launcher_model::looks::evenly(&levels).into_iter().map(|step| (step.at, step.name)).collect();
    rsx! {
        div { class: "lv-dock", "data-live-dock": "{dock.name()}",
            div { class: "lv-dock-head",
                span { class: "lv-dock-name", "{dock.name()}" }
                span { class: "lv-dock-state", if locked { "Locked" } else { "On" } }
                button { class: "lv-letgo", "data-live-press": "let-go", onclick: move |_| on_let_go.call(()), "LET GO" }
            }
            match dock {
                Dock::Ending => rsx! {
                    Fader { label: "Swell", value: busk.ending.as_ref().map_or(0.0, |e| e.strength), queued: None, marks: vec![], set: move |v| send.call(BuskPress::Swell(v)) }
                    div { class: "lv-dock-row",
                        Momentary { word: "CRASH", down: crash, up, send }
                        button { class: "lv-dock-btn", "data-live-press": "next-colour", onclick: move |_| change(send, Change::NextColour), "Next colour" }
                    }
                },
                Dock::Build => rsx! {
                    Fader { label: "Strength", value: busk.build.as_ref().map_or(0.0, |b| b.strength), queued: None, marks: vec![], set: move |v| send.call(BuskPress::BuildFader(v)) }
                    div { class: "lv-xfades", "data-live-length": "{busk.build_length:?}",
                        span { class: "lv-lengths-label", "Over" }
                        button { class: "lv-len", "aria-pressed": if busk.build_length.is_none() { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::BuildLength(None)), "Hand" }
                        for bars in LENGTHS {
                            button { key: "{bars}", class: "lv-len", "aria-pressed": if busk.build_length == Some(bars) { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::BuildLength(Some(bars))), "{bars} bars" }
                        }
                    }
                },
                Dock::Fill => rsx! {
                    Fader { label: "Energy", value: busk.energy, queued: busk.pending.energy, marks, set: move |v| change(send, Change::Energy(v)) }
                    div { class: "lv-dock-row",
                        Momentary { word: "HIT", down: hit, up, send }
                    }
                },
                Dock::Groove => rsx! {
                    div { class: "lv-xfades",
                        span { class: "lv-lengths-label", "Ring" }
                        for (beats , word) in RINGS {
                            button { key: "{word}", class: "lv-len", "aria-pressed": if (busk.groove_beats - beats).abs() < 1e-9 { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::GrooveBeats(beats)), "{word}" }
                        }
                    }
                },
                Dock::Stop | Dock::Hit => rsx! {},
            }
        }
    }
}

/// A big button acting while held (a crash, a hit in the dock); its
/// presses never reach the block's own pointer, so a pad held or locked
/// stays as it is.
#[component]
fn Momentary(word: &'static str, down: Callback<(), Option<BuskPress>>, up: Callback<(), Option<BuskPress>>, send: Callback<BuskPress>) -> Element {
    let mut on = use_signal(|| false);
    let mut release = move || {
        if *on.peek() {
            on.set(false);
            if let Some(press) = up.call(()) {
                send.call(press);
            }
        }
    };
    rsx! {
        button { class: "lv-crash", "aria-pressed": if on() { "true" } else { "false" }, "data-live-press": "{word.to_lowercase()}",
            onpointerdown: move |event: PointerEvent| {
                event.stop_propagation();
                if let Some(press) = down.call(()) {
                    on.set(true);
                    send.call(press);
                }
            },
            // Only its own press stops here: a pad's holding pointer let go
            // over it reaches the block.
            onpointerup: move |event: PointerEvent| {
                if *on.peek() {
                    event.stop_propagation();
                    release();
                }
            },
            onpointerleave: move |_| release(),
            "{word}"
        }
    }
}
