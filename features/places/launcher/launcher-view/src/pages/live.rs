//! The live deck, on Ignition's busk page and at the foot of Macros: the
//! GO MODE bar (now, next beat, queue: what's pending and GO), the energy
//! and focus, the colour theme and NEXT COLOUR, half and double time, and
//! six big pads by meaning: HIT, BUILD, FILL, STOP, STOP GROOVE, ENDING.
//!
//! A pad acts while held and ends on letting go, with a finger or a mouse;
//! slid up past the lock mark it LOCKS and goes on with the pointer up
//! (`launcher_model::gesture`). While one is on, held or locked, its
//! controls take the deck's dock (the energy rows' place): the ending's
//! swell, CRASH and NEXT COLOUR; a build's strength and length; a fill's
//! energy and HIT; the groove's ring; and LET GO, which ends it as letting
//! go of the pad would. The pointer is followed on the whole deck, so a
//! press slid off its pad still locks or ends.

use dioxus::prelude::*;
use launcher_model::busk::{Busk, BuskPress, Change, Focus, GoMode, TimeScale};
use launcher_model::desk::PhoneDesk;
use launcher_model::gesture::{Dock, Gesture, Release};
use launcher_model::live_fx::{FxKind, LENGTHS, LightAsk, Tagged, pick};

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

/// Milliseconds on the clock the busk and the app share.
#[must_use]
pub fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64() * 1000.0)
}

/// A number 0 to 1 that differs press to press.
fn roll() -> f64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
    f64::from(nanos.wrapping_mul(2_654_435_761) % 10_000) / 10_000.0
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

/// The live deck.
#[component]
pub fn LiveDeck(desk: PhoneDesk, on_light: Callback<LightAsk>) -> Element {
    let busk = use_busk();
    let mut pressing = use_signal(|| None::<Press>);
    let send = use_callback(move |press: BuskPress| {
        let mut busk = busk;
        let drives = busk.write().press(press);
        if !drives.is_empty() {
            on_light.call(LightAsk::Drives(drives));
        }
    });
    let now = busk.read().clone();
    let look = now.look.clone();
    let choices = |kind: FxKind| desk.choices(kind, look.as_deref());
    let (hits, finals, builds, fills, stops, swells) = (choices(FxKind::Hit), choices(FxKind::Final), choices(FxKind::Build), choices(FxKind::Fill), choices(FxKind::Stop), choices(FxKind::Swell));
    // What a pad plays, picked as it's pressed.
    let start = {
        let (hits, finals, builds, fills, stops, swells) = (hits.clone(), finals.clone(), builds.clone(), fills.clone(), stops.clone(), swells.clone());
        move |dock: Dock, busk: &Busk, at: f64| -> Option<BuskPress> {
            let finals_or_hits = if finals.is_empty() { &hits } else { &finals };
            match dock {
                Dock::Hit if busk.ending_on() => next_hit(busk, finals_or_hits, true).map(|item| BuskPress::Hit { item: Some(item), at }),
                Dock::Hit => next_hit(busk, &hits, false).map(|item| BuskPress::Hit { item: Some(item), at }),
                Dock::Build => pick(&builds, &[], roll(), false).map(|item| BuskPress::Build { item, at }),
                Dock::Fill => pick(&fills, &[], roll(), false).map(|item| BuskPress::Fill(Some(item))),
                Dock::Stop => {
                    let item = busk.stops.next(&stops, at, roll(), false)?;
                    stops.iter().find(|each| each.item == item).cloned().map(|item| BuskPress::Stop { item: Some(item), at })
                }
                Dock::Groove => Some(BuskPress::Groove { down: true, at }),
                Dock::Ending => Some(BuskPress::EndingDown { swell: pick(&swells, &[], roll(), false), final_hit: next_hit(busk, finals_or_hits, true), at }),
            }
        }
    };
    let finals_for_end = if finals.is_empty() { hits.clone() } else { finals.clone() };
    let finish = use_callback(move |(dock, tap): (Dock, bool)| {
        let at = now_ms();
        let now = busk.peek().clone();
        let press = match dock {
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
    // The pointer followed on the whole deck: slid past the mark, the pad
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
    let levels = desk.levels();
    let themes: Vec<String> = desk.themes.iter().map(|t| t.name.clone()).collect();
    rsx! {
        div { class: "lv", "data-live-deck": "",
            onpointermove: move |event: PointerEvent| {
                if let Some(held) = *pressing.peek()
                    && held.pointer == event.pointer_id()
                    && !held.gesture.locked()
                {
                    let y = event.client_coordinates().y;
                    pressing.set(Some(Press { gesture: held.gesture.moved(y), y, ..held }));
                }
            },
            onpointerup: move |event: PointerEvent| let_go(event.pointer_id()),
            onpointerleave: move |event: PointerEvent| let_go(event.pointer_id()),
            GoBar { busk: now.clone(), send }
            match dock {
                Some(dock) => rsx! {
                    DockPanel { dock, held, levels: levels.clone(), busk: now.clone(), send, hits: hits.clone(), finals: finals.clone(),
                        on_let_go: move |()| {
                            pressing.set(None);
                            finish.call((dock, false));
                        },
                    }
                },
                None => rsx! { StateRows { busk: now.clone(), levels: levels.clone(), themes, send } },
            }
            div { class: "lv-pads",
                for (pad , word) in PADS {
                    button { key: "{word}", class: "lv-pad p{pad as u8}",
                        "aria-pressed": if dock == Some(pad) { "true" } else { "false" },
                        "data-live-pad": "{word}",
                        disabled: empty(pad),
                        onpointerdown: {
                            let start = start.clone();
                            move |event: PointerEvent| {
                                if pressing.peek().is_some_and(|p| !p.gesture.locked()) {
                                    return;
                                }
                                let at = now_ms();
                                let y = event.client_coordinates().y;
                                if let Some(press) = start(pad, &busk.peek(), at) {
                                    pressing.set(Some(Press { dock: pad, gesture: Gesture::down(y, at), pointer: event.pointer_id(), y }));
                                    send.call(press);
                                }
                            }
                        },
                        span { class: "lv-pad-word", "{word}" }
                        if held.is_some_and(|p| p.dock == pad && p.gesture.locked()) {
                            span { class: "lv-pad-lock", Icon { name: I::Pin, size: 14 } "Locked" }
                        }
                    }
                }
            }
        }
    }
}

/// GO MODE, what's pending, GO.
#[component]
fn GoBar(busk: Busk, send: Callback<BuskPress>) -> Element {
    let count = busk.pending.count();
    let mode = busk.go;
    let at = GoMode::ALL.iter().position(|m| *m == mode).unwrap_or(0);
    rsx! {
        div { class: "lv-go", "data-live-go": "{mode.name()}",
            button { class: "lv-mode m{at}", "data-live-press": "go-mode", onclick: move |_| send.call(BuskPress::GoMode),
                span { class: "lv-mode-dot" }
                "{mode.name()}"
            }
            if count > 0 {
                span { class: "lv-pending", "data-live-pending": "{count}",
                    if busk.pending_at.is_some() { "{count} on the beat" } else { "{count} queued" }
                }
                button { class: "lv-clear", "data-live-press": "clear", onclick: move |_| send.call(BuskPress::ClearPending), "Clear" }
                button { class: "lv-gobtn", "data-live-press": "go", onclick: move |_| send.call(BuskPress::Go), "GO" }
            }
        }
    }
}

/// The state rows: the energy, the focus, the theme and its next colour,
/// half and double time, a build's length before it fires. A choice
/// waiting (GO MODE) is badged.
#[component]
fn StateRows(busk: Busk, levels: Vec<String>, themes: Vec<String>, send: Callback<BuskPress>) -> Element {
    let change = move |change: Change| send.call(BuskPress::Change { change, at: now_ms() });
    let energy = busk.energy_of(levels.len());
    let waiting = busk.pending.energy;
    let theme_at = busk.pending.theme.unwrap_or(busk.theme);
    let theme_name = themes.get(theme_at).cloned().unwrap_or_else(|| "No theme".to_owned());
    let next_theme = if themes.is_empty() { 0 } else { (theme_at + 1) % themes.len() };
    let focus = busk.pending.focus.unwrap_or(busk.focus);
    let length = busk.build_length;
    rsx! {
        div { class: "lv-energy", "data-live-energy": "{energy}",
            for (n , name) in levels.into_iter().enumerate() {
                button { key: "{name}", class: "lv-level e{n.min(3)}",
                    "aria-pressed": if n == energy { "true" } else { "false" },
                    "data-queued": if waiting == Some(n) { "true" } else { "false" },
                    onclick: move |_| change(Change::Energy(n)),
                    "{name}"
                }
            }
        }
        div { class: "lv-row",
            div { class: "lv-focus",
                for each in Focus::ALL {
                    button { key: "{each.name()}", class: "lv-focus-b", "aria-pressed": if each == focus { "true" } else { "false" },
                        "data-queued": if busk.pending.focus == Some(each) { "true" } else { "false" },
                        onclick: move |_| change(Change::Focus(each)),
                        "{each.name()}"
                    }
                }
            }
            button { class: "lv-theme", "data-queued": if busk.pending.theme.is_some() { "true" } else { "false" }, disabled: themes.is_empty(), "data-live-press": "theme",
                onclick: move |_| change(Change::Theme(next_theme)),
                Icon { name: I::Layers, size: 16 }
                span { class: "lv-theme-name", "{theme_name}" }
            }
            button { class: "lv-next", "data-queued": if busk.pending.next_colours > 0 { "true" } else { "false" }, disabled: themes.is_empty(), "data-live-press": "next-colour",
                onclick: move |_| change(Change::NextColour),
                "Next colour"
            }
        }
        div { class: "lv-row",
            button { class: "lv-time", "aria-pressed": if busk.time == TimeScale::Half { "true" } else { "false" }, "data-live-press": "half-time", onclick: move |_| send.call(BuskPress::Time(TimeScale::Half)), "½×" }
            button { class: "lv-time", "aria-pressed": if busk.time == TimeScale::Double { "true" } else { "false" }, "data-live-press": "double-time", onclick: move |_| send.call(BuskPress::Time(TimeScale::Double)), "2×" }
            Lengths { length, send, label: "Build" }
        }
    }
}

/// A build's length: by hand, or bars.
#[component]
fn Lengths(length: Option<f32>, send: Callback<BuskPress>, label: &'static str) -> Element {
    rsx! {
        div { class: "lv-lengths", "data-live-length": "{length:?}",
            span { class: "lv-lengths-label", "{label}" }
            button { class: "lv-len", "aria-pressed": if length.is_none() { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::BuildLength(None)), "Hand" }
            for bars in LENGTHS {
                button { key: "{bars}", class: "lv-len", "aria-pressed": if length == Some(bars) { "true" } else { "false" }, onclick: move |_| send.call(BuskPress::BuildLength(Some(bars))), "{bars}" }
            }
        }
    }
}

/// A held or locked pad's controls, in the dock.
#[component]
fn DockPanel(dock: Dock, held: Option<Press>, levels: Vec<String>, busk: Busk, send: Callback<BuskPress>, hits: Vec<Tagged>, finals: Vec<Tagged>, on_let_go: EventHandler<()>) -> Element {
    let toward = held.map_or(0.0, |press| press.gesture.toward_lock(press.y));
    let state = match held {
        Some(press) if press.gesture.locked() => "Locked",
        Some(_) if toward >= 1.0 => "Let go to lock",
        Some(_) => "Slide up to lock",
        None => "On",
    };
    let energy = busk.energy_of(levels.len());
    let crash_palette = if finals.is_empty() { hits.clone() } else { finals.clone() };
    let (crash_busk, hit_busk) = (busk.clone(), busk.clone());
    let crash = use_callback(move |()| next_hit(&crash_busk, &crash_palette, true).map(|item| BuskPress::Hit { item: Some(item), at: now_ms() }));
    let hit = use_callback(move |()| next_hit(&hit_busk, &hits, false).map(|item| BuskPress::Hit { item: Some(item), at: now_ms() }));
    let up = use_callback(move |()| Some(BuskPress::Hit { item: None, at: now_ms() }));
    rsx! {
        div { class: "lv-dock", "data-live-dock": "{dock.name()}",
            div { class: "lv-dock-head",
                span { class: "lv-dock-name", "{dock.name()}" }
                span { class: "lv-dock-state",
                    if held.is_some_and(|p| !p.gesture.locked()) {
                        span { class: "lv-lockmark",
                            span { class: "lv-lockmark-fill", style: "height:{toward * 100.0:.0}%;" }
                        }
                    }
                    "{state}"
                }
                button { class: "lv-letgo", "data-live-press": "let-go", onclick: move |_| on_let_go.call(()), "LET GO" }
            }
            match dock {
                Dock::Ending => rsx! {
                    Level { label: "Swell", value: busk.ending.as_ref().map_or(0.0, |e| e.strength), press: move |v| send.call(BuskPress::Swell(v)) }
                    div { class: "lv-dock-row",
                        Momentary { word: "CRASH", down: crash, up, send }
                        button { class: "lv-dock-btn", "data-live-press": "next-colour", onclick: move |_| send.call(BuskPress::Change { change: Change::NextColour, at: now_ms() }), "Next colour" }
                    }
                },
                Dock::Build => rsx! {
                    Level { label: "Strength", value: busk.build.as_ref().map_or(0.0, |b| b.strength), press: move |v| send.call(BuskPress::BuildFader(v)) }
                    Lengths { length: busk.build_length, send, label: "Over" }
                },
                Dock::Fill => rsx! {
                    div { class: "lv-energy",
                        for (n , name) in levels.into_iter().enumerate() {
                            button { key: "{name}", class: "lv-level e{n.min(3)}", "aria-pressed": if n == energy { "true" } else { "false" },
                                "data-queued": if busk.pending.energy == Some(n) { "true" } else { "false" },
                                onclick: move |_| send.call(BuskPress::Change { change: Change::Energy(n), at: now_ms() }),
                                "{name}"
                            }
                        }
                    }
                    div { class: "lv-dock-row",
                        Momentary { word: "HIT", down: hit, up, send }
                    }
                },
                Dock::Groove => rsx! {
                    div { class: "lv-lengths",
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
/// presses never reach the deck's own pointer, so a pad held or locked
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
            onpointerup: move |event: PointerEvent| {
                event.stop_propagation();
                release();
            },
            onpointerleave: move |event: PointerEvent| {
                event.stop_propagation();
                release();
            },
            "{word}"
        }
    }
}

/// A level in ten big steps, 0 to 1.
#[component]
fn Level(label: &'static str, value: f32, press: EventHandler<f32>) -> Element {
    let on = (value * 10.0).round() as u8;
    rsx! {
        div { class: "lv-level-row", "data-live-level": "{label}",
            span { class: "lv-level-label", "{label}" }
            div { class: "lv-steps",
                for step in 1..=10u8 {
                    button { key: "{step}", class: if step <= on { "lv-step on" } else { "lv-step" },
                        onpointerdown: move |event: PointerEvent| {
                            event.stop_propagation();
                            press.call(f32::from(step) / 10.0);
                        },
                    }
                }
            }
            span { class: "lv-level-pct", "{u32::from(on) * 10}%" }
        }
    }
}
