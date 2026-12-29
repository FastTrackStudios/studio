//! A held fader or pan heard, and written, while the song plays: every move
//! goes to the host's automation writer ([`TouchHost`]), which plays the
//! hand's value and, on a strip in touch, latch or write, writes it down.

use dioxus::prelude::*;
use mixer::StripId;
use mixer_view_model::hit::Drag;
use mixer_view_model::rides::Ride;

/// What a hand on the strips does.
#[derive(Debug, Clone, PartialEq)]
pub enum Touching {
    /// These controls held at these values (the one held and its group).
    Held(Vec<(StripId, Drag, f64)>),
    /// Let go of all of them.
    LetGo,
}

/// Where a held control's moves go: answers the strips on which they're
/// being written to envelopes, where letting go writes no new level of
/// their own. Without a host (a test, a web page) a control is heard once
/// it's let go.
#[derive(Clone, Copy, PartialEq)]
pub struct TouchHost(pub Callback<Touching, Vec<StripId>>);

/// `what` told to the host, if there is one: the strips it's written on.
pub(super) fn touch(host: Option<TouchHost>, what: Touching) -> Vec<StripId> {
    host.map(|host| host.0.call(what)).unwrap_or_default()
}

/// Where the envelopes play the strips' controls now, kept by the host as
/// the song moves. Without one every fader is drawn at its own level.
#[derive(Clone, Copy, PartialEq)]
pub struct RidesHost(pub ReadSignal<Vec<Ride>>);

/// The strips' controls their envelopes move, given to the canvas and to
/// the pointer (a fader is taken hold of where it's seen): a leaf of its
/// own, so a ride playing renders this alone. A held control is the hand's.
#[component]
pub(super) fn RideCopy(meters: mixer_canvas::Meters, drafts: mixer_store::Drafts, scene: Shared) -> Element {
    let Some(host) = try_use_context::<RidesHost>() else {
        return rsx! {};
    };
    let rides = host.0.read();
    let mut moved = std::collections::HashMap::<String, mixer_canvas::Moved>::new();
    let mut scene = scene.0.borrow_mut();
    for ride in rides.iter() {
        let (id, drag) = ride.on;
        let guid = mixer_view_model::guid_of(id);
        if drafts.get(&guid, crate::controls::Held::of(drag)).is_some() {
            continue;
        }
        let strip = scene.strips.iter_mut().find(|strip| strip.id == id);
        if let Drag::Send(send) = drag {
            // Of all its sends the strip shows one.
            if let Some(shown) = strip.and_then(|strip| strip.send.as_mut()).filter(|shown| shown.id == send) {
                shown.gain = ride.value;
                moved.entry(guid).or_default().send = Some((ride.value, super::strip::level_label(ride.value)));
            }
            continue;
        }
        let to = moved.entry(guid).or_default();
        if drag == Drag::Volume {
            to.fader = Some((
                mixer_view_model::fader::fader_position(ride.value),
                ride.value,
                super::strip::level_label(ride.value),
            ));
            if let Some(strip) = strip {
                strip.volume = ride.value;
            }
        } else {
            let pan = ride.value.clamp(-1.0, 1.0);
            to.pan = Some(pan);
            if let Some(strip) = strip {
                strip.pan = pan;
            }
        }
    }
    meters.move_to(moved);
    rsx! {}
}

/// The strips the pointer reads, shared with it: the same ones or not.
#[derive(Clone)]
pub(super) struct Shared(pub mixer_view_model::pointer::SceneRef);

impl PartialEq for Shared {
    fn eq(&self, _: &Shared) -> bool {
        // The mixer drawn again has put the strips' own levels back in it.
        false
    }
}
