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
        } else if drag == Drag::Pan {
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

/// A peer's display value and identity on a control of this bank.
#[derive(Clone, Debug, PartialEq)]
pub struct PeerHand {
    pub ride: Ride,
    pub name: String,
    pub hue: u16,
}

#[derive(Clone, Copy)]
pub struct Hands {
    pub others: ReadSignal<Vec<PeerHand>>,
    pub warn: Callback<String>,
}

impl Hands {
    pub(super) fn busy(self, id: StripId, drag: Drag) -> bool {
        let Some(name) = self.others.peek().iter().find(|p| p.ride.on == (id, drag)).map(|p| p.name.clone()) else {
            return false;
        };
        self.warn.call(name);
        true
    }
}

impl PeerHand {
    pub(super) fn show(&self, track: &mut mixer_view_model::Strip) {
        let value = self.ride.value;
        match self.ride.on.1 {
            Drag::Volume => track.volume = value,
            Drag::Pan => track.pan = value,
            Drag::Width => track.width = value,
            Drag::Send(id) => {
                if let Some(send) = track.send.as_mut().filter(|s| s.id == id) {
                    send.gain = value
                }
            }
            Drag::Trim => track.trim = value,
        }
    }

    pub(super) fn badge(&self, values: ::theme::pages::Values) -> ::theme::pages::Values {
        let (field, color) = match self.ride.on.1 {
            Drag::Volume => ("track.held_by", "track.held_color"),
            Drag::Pan => ("track.pan_holder", "track.pan_color"),
            Drag::Width => ("track.width_holder", "track.width_color"),
            Drag::Send(_) => ("track.send_holder", "track.send_color"),
            Drag::Trim => ("track.trim_holder", "track.trim_color"),
        };
        let (label, _) = ::theme::pages::fit_label(&self.name, 38., 10., 9., 0.);
        values.text(field, &label).color(color, ::theme::pages::person_color(self.hue))
    }
}
