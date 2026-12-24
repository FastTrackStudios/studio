//! The fixture tester: one fixture of the rig held channel by channel above
//! the show, so the light in the room and the stage drawn from the same
//! bytes can be compared. A control per channel, grouped by what it drives
//! (a fader, an emitter in its colour, a wheel's slots as buttons, pan and
//! tilt a pad with fine steps, a raw byte), or every channel as its byte
//! (Raw DMX); Home (open white, full, centred) and Release (back to the
//! show). Every change is one press holding the whole fixture
//! (`playback.test_fixture`); leaving gives it back.

use dioxus::prelude::*;
use fixture::Attribute;
use fixture_test::{Control, Group, Kind, PAN_HALF, Slot, TILT_HALF, TestedFixture, Tester};
use playback::PlaybackAction;

use crate::icons::{I, Icon};

/// The tester's own sheet, carried with it so it looks the same in the
/// desktop's pane and on the phone.
const STYLE: &str = include_str!("../../assets/fixture-test.css");

/// The pad's side, logical px.
pub const PAD: f64 = 232.0;

/// Pan and tilt, degrees, at a point `x`, `y` of the pad (top is tilt up).
#[must_use]
pub fn pad_point(x: f64, y: f64) -> (f32, f32) {
    let across = (x / PAD).clamp(0.0, 1.0) as f32;
    let down = (y / PAD).clamp(0.0, 1.0) as f32;
    ((across * 2.0 - 1.0) * PAN_HALF, (1.0 - down * 2.0) * TILT_HALF)
}

/// Where pan and tilt put the pad's dot, percent across and down.
#[must_use]
pub fn pad_place(pan: f32, tilt: f32) -> (f32, f32) {
    (
        ((pan / PAN_HALF + 1.0) / 2.0 * 100.0).clamp(0.0, 100.0),
        ((1.0 - tilt / TILT_HALF) / 2.0 * 100.0).clamp(0.0, 100.0),
    )
}

/// The tester for `fixture`: held at home as it opens, given back to the
/// show when it closes. `on_test` is told each press (a test or a
/// release); `on_close`, when given, is the way back.
#[component]
pub fn FixtureTester(
    fixture: TestedFixture,
    on_test: EventHandler<PlaybackAction>,
    #[props(default)] on_close: Option<EventHandler<()>>,
) -> Element {
    let chan = fixture.chan;
    let fx = use_signal(|| fixture.clone());
    let mut tester = use_signal(|| Tester::home(&fixture));
    let mut held = use_signal(|| true);
    let mut raw = use_signal(|| false);
    // A several-lamp fixture's colour, every lamp at once (`None`) or one.
    let mut lamp = use_signal(|| None::<u8>);
    use_hook(move || on_test.call(tester.peek().action(&fx.peek())));
    use_drop(move || on_test.call(PlaybackAction::ReleaseTest { chan: Some(chan) }));
    let mut hold = move || {
        held.set(true);
        on_test.call(tester.peek().action(&fx.peek()));
    };
    let set = use_callback(move |(attr, value): (Attribute, f32)| {
        tester.write().set(&fx.peek(), &attr, value);
        hold();
    });
    let set_at = use_callback(move |(offset, value): (u16, f32)| {
        tester.write().set_at(offset, value);
        hold();
    });
    let set_raw = use_callback(move |(offset, byte): (u16, u8)| {
        tester.write().set_raw(offset, byte);
        hold();
    });
    let now = tester();
    let address = fixture
        .address
        .map_or_else(|| "Off the wire".to_owned(), |(universe, start)| format!("{universe}.{start:03}"));
    rsx! {
        style { {STYLE} }
        div { class: "ft", "data-fixture-test": "{chan}", "data-fixture-held": "{held}",
            div { class: "ft-head",
                if let Some(on_close) = on_close {
                    button { class: "ft-back", title: "Back to the addresses", "data-fixture-press": "close", onclick: move |_| on_close.call(()),
                        Icon { name: I::ArrowLeft, size: 20 }
                    }
                }
                div { class: "ft-head-words",
                    span { class: "ft-name", "{fixture.name}" }
                    span { class: "ft-kind", "{fixture.kind} · {address} · {fixture.map.footprint} ch" }
                }
                span { class: if held() { "ft-state on" } else { "ft-state" }, if held() { "Held" } else { "The show's" } }
            }
            div { class: "ft-acts",
                button { class: "ft-act main", "data-fixture-press": "home",
                    onclick: move |_| {
                        tester.set(Tester::home(&fx.peek()));
                        hold();
                    },
                    Icon { name: I::Bulb, size: 18 }
                    "Home"
                }
                button { class: "ft-act", disabled: !held(), "data-fixture-press": "release",
                    onclick: move |_| {
                        held.set(false);
                        on_test.call(PlaybackAction::ReleaseTest { chan: Some(chan) });
                    },
                    "Release"
                }
            }
            if fixture.address.is_none() {
                p { class: "ft-note", "This fixture isn't on the wire: the stage shows it, the room can't." }
            }
            div { class: "dk-seg ft-seg", role: "tablist",
                button { class: "dk-seg-btn", role: "tab", "aria-selected": if raw() { "false" } else { "true" }, "data-fixture-view": "controls", onclick: move |_| raw.set(false), "Controls" }
                button { class: "dk-seg-btn", role: "tab", "aria-selected": if raw() { "true" } else { "false" }, "data-fixture-view": "raw", onclick: move |_| raw.set(true), "Raw DMX" }
            }
            if raw() {
                RawChannels { fixture: fixture.clone(), tester: now.clone(), set_raw }
            } else {
                if !fixture.lamps.is_empty() {
                    section { class: "ft-group", "data-fixture-lamps": "{fixture.lamps.len()}",
                        h3 { class: "ft-h", "Lamps" }
                        div { class: "ft-slots",
                            button { class: "ft-slot", "aria-pressed": if lamp().is_none() { "true" } else { "false" }, "data-fixture-lamp": "all", onclick: move |_| lamp.set(None), "All" }
                            for each in fixture.lamps.iter().map(|l| l.cell) {
                                button { key: "{each}", class: "ft-slot", "aria-pressed": if lamp() == Some(each) { "true" } else { "false" }, "data-fixture-lamp": "{each}",
                                    onclick: move |_| lamp.set(Some(each)),
                                    if each == 0 { "Shared" } else { "{each}" }
                                }
                            }
                        }
                        p { class: "ft-note",
                            match lamp().and_then(|cell| fixture.lamps.iter().find(|l| l.cell == cell)) {
                                Some(one) if one.cell == 0 => format!("{}: the channels that colour the whole fixture", one.name),
                                Some(one) => format!("{}: its own channels only", one.name),
                                None => "Every lamp's copy together".to_owned(),
                            }
                        }
                    }
                }
                for (group , controls) in fixture.controls() {
                    if let controls = controls.into_iter().filter(|c| match c.lamp {
                        Some(cell) => lamp() == Some(cell),
                        None => lamp().is_none() || fixture.lamp_of(c.offset).is_none(),
                    }).collect::<Vec<_>>() && !controls.is_empty() {
                        section { key: "{group.name()}", class: "ft-group", "data-fixture-group": "{group.name()}",
                            h3 { class: "ft-h", "{group.name()}" }
                            for control in controls {
                                ControlRow { key: "{control.offset}-{control.lamp:?}", control, tester: now.clone(), group, set, set_at, set_raw }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One channel's control, as its kind plays it.
#[component]
fn ControlRow(
    control: Control,
    tester: Tester,
    group: Group,
    set: Callback<(Attribute, f32)>,
    set_at: Callback<(u16, f32)>,
    set_raw: Callback<(u16, u8)>,
) -> Element {
    let attr = control.attr.clone();
    let offset = control.offset;
    // One lamp's copy is set alone; every other control sets the attribute.
    let one = control.lamp.is_some();
    let put = move |attr: Attribute, v: f32| if one { set_at.call((offset, v)) } else { set.call((attr, v)) };
    match &control.kind {
        Kind::Level => {
            let value = if one { tester.value_at(offset, &attr) } else { tester.value(&attr) };
            rsx! { Fader { label: control.label.clone(), value, colour: "#ff8a1f".to_owned(), offset, on_change: move |v| put(attr.clone(), v) } }
        }
        Kind::Emitter(channel) => {
            let value = if one { tester.value_at(offset, &attr) } else { tester.value(&attr) };
            rsx! { Fader { label: control.label.clone(), value, colour: fixture_test::colour_css(*channel).to_owned(), offset, on_change: move |v| put(attr.clone(), v) } }
        }
        Kind::Wheel(slots) => {
            let value = if one { tester.value_at(offset, &attr) } else { tester.value(&attr) };
            rsx! { Wheel { slots: slots.clone(), value, colours: group == Group::ColourWheel, offset, on_pick: move |v| put(attr.clone(), v) } }
        }
        Kind::Pad { fine } => {
            let (pan, tilt) = (tester.value(&Attribute::Pan), tester.value(&Attribute::Tilt));
            rsx! { PanTilt { pan, tilt, fine: *fine, set } }
        }
        Kind::Byte => {
            let byte = tester.raw.get(&control.offset).copied().unwrap_or(0);
            rsx! { ByteRow { label: control.label.clone(), offset: control.offset, byte, set_raw: Some(set_raw), on_byte: move |_| {} } }
        }
    }
}

/// A fader 0 to 1: a drawn track with a range input over it.
#[component]
fn Fader(label: String, value: f32, colour: String, offset: u16, on_change: EventHandler<f32>) -> Element {
    let percent = (value.clamp(0.0, 1.0) * 100.0).round();
    rsx! {
        div { class: "ft-row", "data-fixture-control": "{label}", "data-fixture-offset": "{offset}",
            span { class: "ft-label", "{label}" }
            div { class: "ft-track",
                div { class: "ft-fill", style: "width: {percent}%; background: {colour};" }
                input { class: "ft-range", r#type: "range", min: "0", max: "1000", step: "1", value: "{(value * 1000.0).round()}",
                    oninput: move |event: FormEvent| if let Ok(v) = event.value().parse::<f32>() { on_change.call(v / 1000.0) },
                }
            }
            span { class: "ft-value", "{percent}%" }
        }
    }
}

/// A wheel's slots as buttons, the one under the value lit.
#[component]
fn Wheel(slots: Vec<Slot>, value: f32, colours: bool, offset: u16, on_pick: EventHandler<f32>) -> Element {
    let near = slots
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| (a.value - value).abs().total_cmp(&(b.value - value).abs()))
        .map(|(n, _)| n);
    rsx! {
        div { class: "ft-slots", "data-fixture-offset": "{offset}",
            for (n , slot) in slots.into_iter().enumerate() {
                button { key: "{n}", class: "ft-slot", "aria-pressed": if near == Some(n) { "true" } else { "false" }, "data-fixture-slot": "{slot.name}",
                    onclick: move |_| on_pick.call(slot.value),
                    if colours && !slot.colour.is_empty() {
                        span { class: "ft-swatch", style: "background: {slot.colour};" }
                    }
                    "{slot.name}"
                }
            }
        }
    }
}

/// Pan and tilt: a pad (press or drag) and steps for the last degree.
#[component]
fn PanTilt(pan: f32, tilt: f32, fine: bool, set: Callback<(Attribute, f32)>) -> Element {
    let mut dragging = use_signal(|| false);
    let (left, top) = pad_place(pan, tilt);
    let point = move |event: MouseEvent| {
        let at = event.element_coordinates();
        let (pan, tilt) = pad_point(at.x, at.y);
        set.call((Attribute::Pan, pan));
        set.call((Attribute::Tilt, tilt));
    };
    let step = if fine { 0.1 } else { 1.0 };
    rsx! {
        div { class: "ft-pad-row",
            div { class: "ft-pad", style: "width: {PAD}px; height: {PAD}px;", "data-fixture-pad": "",
                onmousedown: move |event| { dragging.set(true); point(event); },
                onmousemove: move |event| if dragging() { point(event) },
                onmouseup: move |_| dragging.set(false),
                onmouseleave: move |_| dragging.set(false),
                div { class: "ft-pad-h" }
                div { class: "ft-pad-v" }
                div { class: "ft-pad-dot", style: "left: {left}%; top: {top}%;" }
            }
            div { class: "ft-pad-steps",
                Steps { label: "Pan".to_owned(), value: pan, step, on_by: move |by: f32| set.call((Attribute::Pan, pan + by)) }
                Steps { label: "Tilt".to_owned(), value: tilt, step, on_by: move |by: f32| set.call((Attribute::Tilt, tilt + by)) }
                button { class: "ft-centre", "data-fixture-press": "centre",
                    onclick: move |_| {
                        set.call((Attribute::Pan, 0.0));
                        set.call((Attribute::Tilt, 0.0));
                    },
                    "Centre"
                }
            }
        }
    }
}

/// One of pan or tilt in degrees, stepped down and up.
#[component]
fn Steps(label: String, value: f32, step: f32, on_by: EventHandler<f32>) -> Element {
    rsx! {
        div { class: "ft-steps", "data-fixture-steps": "{label}",
            span { class: "ft-steps-label", "{label}" }
            button { class: "ft-step", title: "{label} down", onclick: move |_| on_by.call(-step), "−" }
            span { class: "ft-steps-value", "{value:.1}°" }
            button { class: "ft-step", title: "{label} up", onclick: move |_| on_by.call(step), "+" }
        }
    }
}

/// Every channel of the footprint as its byte, each settable.
#[component]
fn RawChannels(fixture: TestedFixture, tester: Tester, set_raw: Callback<(u16, u8)>) -> Element {
    let bytes = tester.bytes(&fixture);
    let start = fixture.address.map(|(_, start)| start);
    let count = bytes.len();
    rsx! {
        div { class: "ft-raw", "data-fixture-raw": "{count}",
            for (offset , byte) in bytes {
                ByteRow {
                    key: "{offset}",
                    label: match start {
                        Some(start) => format!("{:03} · {}", start + offset, fixture.channel_label(offset)),
                        None => format!("+{} · {}", offset + 1, fixture.channel_label(offset)),
                    },
                    offset,
                    byte,
                    set_raw: Some(set_raw),
                    on_byte: move |_| {},
                }
            }
        }
    }
}

/// A byte, 0 to 255: steps and a track. `set_raw`, when given, takes it
/// as the channel's byte; else `on_byte` does.
#[component]
fn ByteRow(label: String, offset: u16, byte: u8, set_raw: Option<Callback<(u16, u8)>>, on_byte: EventHandler<u8>) -> Element {
    let put = move |b: u8| match set_raw {
        Some(set_raw) => set_raw.call((offset, b)),
        None => on_byte.call(b),
    };
    let percent = f32::from(byte) / 255.0 * 100.0;
    rsx! {
        div { class: "ft-row byte", "data-fixture-byte": "{offset}",
            span { class: "ft-label", "{label}" }
            button { class: "ft-step", title: "Down one", onclick: move |_| put(byte.saturating_sub(1)), "−" }
            div { class: "ft-track",
                div { class: "ft-fill", style: "width: {percent}%;" }
                input { class: "ft-range", r#type: "range", min: "0", max: "255", step: "1", value: "{byte}",
                    oninput: move |event: FormEvent| if let Ok(b) = event.value().parse::<u8>() { put(b) },
                }
            }
            button { class: "ft-step", title: "Up one", onclick: move |_| put(byte.saturating_add(1)), "+" }
            span { class: "ft-value", "{byte}" }
        }
    }
}

/// The rig's fixtures to pick one to test, by number: the desktop's list.
#[component]
pub fn FixturePicker(fixtures: Vec<TestedFixture>, picked: Option<u32>, on_pick: EventHandler<u32>) -> Element {
    let count = fixtures.len();
    rsx! {
        style { {STYLE} }
        div { class: "ft-list", "data-fixture-list": "{count}",
            if fixtures.is_empty() {
                p { class: "ft-note", "The rig has no fixture of a known type to test." }
            }
            for fixture in fixtures {
                button { key: "{fixture.chan}", class: if picked == Some(fixture.chan) { "ft-pick on" } else { "ft-pick" }, "data-fixture-pick": "{fixture.chan}",
                    onclick: move |_| on_pick.call(fixture.chan),
                    span { class: "ft-pick-n", "{fixture.chan}" }
                    span { class: "ft-pick-words",
                        span { class: "ft-pick-name", "{fixture.name}" }
                        span { class: "ft-pick-kind", "{fixture.kind}" }
                    }
                }
            }
        }
    }
}
