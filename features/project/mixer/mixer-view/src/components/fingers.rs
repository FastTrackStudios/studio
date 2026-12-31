//! Finger input for the mixer's canvas. The active theme places every
//! target. Native horizontal scrolling moves the same camera as the wheel.
use crate::controls::{Execute, run};
use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::{Strip, fader, gesture};
use track::TrackId;

/// A compact strip keeps its full touch width at every height.
pub fn compact_width(_height: f32) -> f32 {
    88.
}

/// In a short window the switches and fader need a column each.
pub fn width(height: f32) -> f32 {
    if height < 414. { 134. } else { 67. }
}

/// How long a folder's name is held for its meter, milliseconds: let go
/// sooner it folds.
const HELD_MS: f64 = 450.;

#[derive(Clone, Copy, PartialEq)]
pub struct Fingers {
    pub bank: Signal<f64>,
    pub folded: Signal<Vec<TrackId>>,
    pub fx: Callback<StripId>,
    pub hold: Callback<bool>,
    pub now: Callback<(), f64>,
    pub buses: Option<Callback<()>>,
}

#[derive(Clone, Copy)]
struct Drag {
    id: StripId,
    pointer: i32,
    pan: bool,
    from: f64,
    x: f64,
    y: f64,
    way: f64,
    moving: bool,
    locked: bool,
}

#[derive(Clone, Copy)]
pub(super) struct Hand {
    peers: Option<crate::Hands>,
    touches: Option<crate::TouchHost>,
    pub(super) notice: mixer_store::LockNotice,
    drag: Signal<Option<Drag>>,
    tap: Signal<Option<(StripId, bool, f64)>>,
    /// When a folder's name was pressed.
    pressed: Signal<Option<f64>>,
    meter: Option<super::mixer::TrackMeter>,
}

impl Hand {
    /// `track`'s meter card, or away with it when it's the one open.
    fn meters(self, track: TrackId, at: f64) {
        let Some(super::mixer::TrackMeter(mut shown)) = self.meter else {
            return;
        };
        let other = shown.peek().is_none_or(|(on, _)| on != track);
        shown.set(other.then_some((track, at)));
    }
}

pub(super) fn use_hand(host: Option<Fingers>) -> Hand {
    let hand = Hand {
        peers: try_use_context(),
        touches: try_use_context(),
        notice: mixer_store::LockNotice::use_new(),
        drag: use_signal(|| None),
        tap: use_signal(|| None),
        pressed: use_signal(|| None),
        meter: try_use_context(),
    };
    use_drop(move || {
        if let Some(host) = host
            && hand.drag.peek().is_some_and(|d| d.moving)
        {
            super::touch::touch(hand.touches, crate::Touching::LetGo);
            host.hold.call(false)
        }
    });
    hand
}

impl Hand {
    fn finish(mut self, host: Fingers, execute: Execute, pointer: i32, up: bool) {
        let Some(d) = self.drag.peek().filter(|d| d.pointer == pointer) else {
            return;
        };
        self.drag.set(None);
        if d.locked {
            return;
        }
        if d.moving {
            super::touch::touch(self.touches, crate::Touching::LetGo);
            host.hold.call(false);
            return;
        }
        let now = host.now.call(());
        let twice = up
            && self
                .tap
                .peek()
                .is_some_and(|(id, pan, then)| id == d.id && pan == d.pan && now - then < 320.);
        self.tap.set((up && !twice).then_some((d.id, d.pan, now)));
        if twice {
            run(
                execute,
                "reset",
                if d.pan {
                    gesture::set_pan(d.id, 0.)
                } else {
                    gesture::set_volume(d.id, 1.)
                },
            );
        }
    }

    fn moved(mut self, host: Fingers, execute: Execute, event: PointerEvent) {
        let Some(mut d) = self.drag.peek().filter(|d| d.pointer == event.pointer_id()) else {
            return;
        };
        let at = event.client_coordinates();
        if !d.moving {
            let (dx, dy) = ((at.x - d.x).abs(), (at.y - d.y).abs());
            if dx.hypot(dy) < 10. {
                return;
            }
            self.tap.set(None);
            if dy <= dx * 1.7 {
                self.drag.set(None);
                return;
            }
            if d.locked {
                self.drag.set(None);
                self.notice.show(d.id);
                return;
            }
            d.y = at.y;
            d.moving = true;
            self.drag.set(Some(d));
            host.hold.call(true);
        } else {
            let delta = d.y - at.y;
            let drag = if d.pan {
                mixer_view_model::hit::Drag::Pan
            } else {
                mixer_view_model::hit::Drag::Volume
            };
            if self.peers.is_some_and(|p| p.busy(d.id, drag)) {
                return;
            }
            let value = if d.pan {
                (d.from + delta / 90.).clamp(-1., 1.)
            } else {
                fader::gain((d.from + delta / d.way).clamp(0., 1.))
            };
            super::touch::touch(self.touches, crate::Touching::Held(vec![(d.id, drag, value)]));
            run(
                execute,
                "mixer",
                if d.pan {
                    gesture::set_pan(d.id, value)
                } else {
                    gesture::set_volume(d.id, value)
                },
            );
        }
        event.prevent_default();
    }
}

/// A scroller can present a scroll before delivering its event. Move the
/// drawing in whole steps within the content, leaving at least 120 px
/// ready on either side. Never extend the scroll range at the far edge.
pub(super) fn paint_window(left: f64, room: f64, length: f64) -> (f64, f64) {
    const STEP: f64 = 48.;
    const PAD: f64 = 3. * STEP;
    let width = (room + 2. * PAD).min(length);
    let origin = (left / STEP).round() * STEP - PAD;
    (origin.clamp(0., length - width), width)
}

pub(super) fn surface(
    mut host: Fingers,
    hand: Hand,
    execute: Execute,
    strips: &mixer_canvas::Strips,
    shown: &[(Strip, bool, bool)],
    layout: &[std::cell::OnceCell<::theme::pages::Places>],
    (viewport, height): (f64, f64),
    master: bool,
    scroll_by: crate::remote::Scroll,
    mut native: Signal<Option<std::rc::Rc<MountedData>>>,
    canvas: Element,
    camera: f64,
    canvas_width: Option<f64>,
    compact: bool,
) -> Element {
    let left = if master { 0. } else { (host.bank)() };
    let width = strips.width;
    let length = strips.length();
    // The canvas and finger targets use the same cached hit areas. Leave
    // a bank on each side ready for a fast native scroll.
    // A full-width compact bank moves in the native scroller shared with
    // the insert columns. It must let horizontal gestures reach that parent.
    let span = canvas_width.map_or_else(|| "100%".to_owned(), |width| format!("{width}px"));
    let outside = compact && length <= viewport + 0.5;
    let overflow = if outside {
        "overflow:clip;"
    } else {
        "overflow-x:auto; overflow-y:hidden; overscroll-behavior:contain;"
    };
    let room = viewport.max(width * 5.);
    let visible = strips.between(left - room, left + 2. * room);
    let offset = visible.start as f64 * width;
    let controls = Controls {
        host,
        hand,
        execute,
        master,
    };
    rsx! {
        div {
            style: "position:absolute; inset:0; {overflow} scrollbar-width:none;",
            onmousedown: move |e| e.stop_propagation(),
            ondoubleclick: move |e| e.stop_propagation(),
            onwheel: move |e| if !outside { e.stop_propagation() },
            onmounted: move |evt| async move {
                native.set(Some(evt.data()));
                if left > 0. {
                    let _ = evt.scroll(dioxus::html::geometry::PixelsVector2D::new(left, 0.), ScrollBehavior::Instant).await;
                }
            },
            onscroll: move |evt| {
                if !master {
                    let x = evt.scroll_left();
                    if scroll_by(mixer::MixerViewAction::ScrollMixerTo { x }).is_ok() {
                        host.bank.set(x);
                    }
                }
            },
            onpointermove: move |e| hand.moved(host, execute, e),
            onpointerup: move |e| hand.finish(host, execute, e.pointer_id(), true),
            onpointercancel: move |e| hand.finish(host, execute, e.pointer_id(), false),
            onpointerleave: move |e| if e.pointer_type() != "touch" { hand.finish(host, execute, e.pointer_id(), false) },
            // A fling advances native layout before the next scroll event.
            // Put the canvas at its own camera origin in that same content:
            // the native displacement applies to pixels and targets together.
            div { "data-bank-camera": "{camera}", style: "position:absolute; top:0; bottom:0; left:{camera}px; width:{span}; pointer-events:none;",
                {canvas}
            }
            div { style: "display:flex; box-sizing:border-box; padding-left:{offset}px; width:{length}px; height:100%;",
                for index in visible {
                    {
                        let (track, stepped, _) = &shown[index];
                        let strip = &strips.strips[index];
                        let top = if *stepped { strips.step_h } else { 0. };
                        let places = layout[index].get_or_init(|| {
                            strips.pages.places(mixer_canvas::STRIP, (width, (height - top).max(1.)), &strip.values)
                        });
                        rsx! {
                            div {
                                key: "{track.guid}", "data-touch-strip": "{track.name}",
                                style: "position:relative; flex:none; width:{width}px; height:100%;",
                                for (area, rect) in &places.targets {
                                    {controls.target(track, area, *rect, top)}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Controls {
    host: Fingers,
    hand: Hand,
    execute: Execute,
    master: bool,
}

impl Controls {
    fn target(self, track: &Strip, area: &str, rect: kurbo::Rect, top: f64) -> Element {
        let Self {
            mut host,
            mut hand,
            execute,
            master,
        } = self;
        let style = format!(
            "position:absolute; left:{}px; top:{}px; width:{}px; height:{}px; min-width:0; min-height:0; padding:0; border:0; background:transparent;",
            rect.x0,
            top + rect.y0,
            rect.width(),
            rect.height()
        );
        let (name, id) = (&track.name, track.id);
        match area {
            "fader" | "pan" => {
                let pan = area == "pan";
                let from = if pan { track.pan } else { fader::position(track.volume) };
                // A short readout is dragged beyond its edges. Give it enough
                // travel to make small changes with a finger.
                let way = (rect.height() - 24.).max(128.);
                let disabled = !pan && track.volume_locked;
                rsx! {
                    div {
                        style: "{style} touch-action:pan-x;", "data-touch-fader": if !pan { "" },
                        "data-pointer-capture": "", role: "slider", aria_label: "{name} {area}",
                        aria_orientation: "vertical", aria_valuemin: if pan { "-1" } else { "0" },
                        aria_valuemax: "1", aria_valuenow: "{from}", aria_disabled: "{disabled}",
                        onpointerdown: move |e: PointerEvent| {
                            let drag=if pan {mixer_view_model::hit::Drag::Pan}else{mixer_view_model::hit::Drag::Volume};
                            if hand.drag.peek().is_some() || hand.peers.is_some_and(|p|p.busy(id,drag)) { return; }
                            let at = e.client_coordinates();
                            hand.drag.set(Some(Drag {
                                id, pointer: e.pointer_id(), pan, from, x: at.x, y: at.y, way, moving: false, locked: disabled,
                            }));
                        }
                    }
                }
            }
            "fx" => rsx! {
                button { style, "data-touch": "effects", aria_label: "{name} effects", onclick: move |_| host.fx.call(id) }
            },
            "mute" | "solo" => {
                let edit = if area == "mute" {
                    Some(gesture::toggle_mute(track))
                } else {
                    gesture::toggle_solo(track)
                };
                let on = if area == "mute" { track.muted } else { track.soloed };
                rsx! {
                    button {
                        style, "data-touch": "{area}", aria_label: "{area} {name}", aria_pressed: "{on}",
                        onclick: move |_| run(execute, "mixer", edit.clone())
                    }
                }
            }
            "folder" if let StripId::Track(track) = id => rsx! {
                button {
                    style, "data-touch-into": "",
                    aria_label: if hand.meter.is_some() { "Fold {name}, or hold for its meter" } else { "Fold {name}" },
                    onpointerdown: move |_| hand.pressed.set(Some(host.now.call(()))),
                    onclick: move |e| {
                        let held = hand.pressed.take().is_some_and(|then| host.now.call(()) - then >= HELD_MS);
                        if held && hand.meter.is_some() {
                            hand.meters(track, e.client_coordinates().x);
                            return;
                        }
                        let mut folded = host.folded.write();
                        if let Some(i) = folded.iter().position(|f| *f == track) {
                            folded.remove(i);
                        } else {
                            folded.push(track);
                        }
                    }
                }
            },
            "name" if master && let Some(open) = host.buses => rsx! {
                button { style, "data-touch": "buses", aria_label: "Choose monitor mix", onclick: move |_| open.call(()) }
            },
            "name" if let (StripId::Track(track), Some(_)) = (id, hand.meter) => rsx! {
                button {
                    style, "data-touch": "meter", aria_label: "Live meter of {name}",
                    onclick: move |e| hand.meters(track, e.client_coordinates().x)
                }
            },
            _ => rsx! {},
        }
    }
}

#[test]
fn a_fling_can_advance_before_the_next_scroll_event() {
    for room in [293_f64, 335., 820.] {
        for length in [603., 4020., 13400.] {
            let end = (length - room).max(0_f64);
            for x in 0..=end as usize {
                let (origin, width) = paint_window(x as f64, room, length);
                assert!(origin >= 0. && origin + width <= length);
                assert!(width <= room + 288.);
                for delta in [-120., 120.] {
                    let shown = (x as f64 + delta).clamp(0., end);
                    assert!(origin <= shown && origin + width >= (shown + room).min(length));
                }
            }
        }
    }
}
