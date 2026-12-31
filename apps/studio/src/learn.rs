//! The mixer's controls given to a controller's knobs and faders: what the
//! engine's surfaces have of each, and one waited for.

use action_call::{Call, Value};
use control_surface::{Guard, Shows, SurfaceAction, Surfaces, Target};
use dioxus::prelude::*;
use mixer::StripId;
use mixer_view::LearnHost;
use mixer_view_model::hit::Control;
use mixer_view_model::learn::{self, Learn, Learned};

use crate::screen::Screen;

/// How often the surfaces are asked whether it was moved, while waiting.
const LOOK: std::time::Duration = std::time::Duration::from_millis(100);

/// What a controller's does to strip `id`'s `control`; none for one it can't.
fn target(id: StripId, control: Control) -> Option<Target> {
    let strip = match id {
        StripId::Track(track) => Value::Uint(track.0),
        StripId::Master(_) => Value::Text("master".into()),
    };
    let call = |name: &str| Call::new(name).with("id", strip.clone());
    let moves = |name, argument: &str, shows| Target::Move {
        call: call(name),
        argument: argument.into(),
        shows: Some(shows),
    };
    let toggles = |name, argument: &str, shows| Target::Toggle {
        call: call(name),
        argument: argument.into(),
        shows,
    };
    Some(match control {
        Control::Fader => moves("mixer.set_volume", "gain", Shows::Volume),
        Control::Pan => moves("mixer.set_pan", "pan", Shows::Pan),
        Control::Mute => toggles("mixer.set_mute", "muted", Shows::Muted),
        Control::Solo => toggles("mixer.set_solo", "soloed", Shows::Soloed),
        Control::Arm => toggles("mixer.set_record_arm", "armed", Shows::Armed),
        _ => return None,
    })
}

/// What `surfaces` have of strip `id`'s `control`.
fn learned(surfaces: &Surfaces, id: StripId, control: Control) -> Learned {
    let Some(target) = target(id, control) else {
        return Learned::default();
    };
    Learned {
        waiting: surfaces.learning().is_some_and(|learning| learning.target.call() == target.call()),
        by: target.call().map_or_else(Vec::new, |call| learned_by(surfaces, call)),
    }
}

/// What was learned for `call` taken off every control.
pub(crate) fn forgotten(surfaces: &Surfaces, call: &Call) -> Vec<SurfaceAction> {
    let forget = |(surface, mapping): (&control_surface::Surface, &control_surface::Mapping)| SurfaceAction::UnmapControl {
        surface: surface.id.clone(),
        control: mapping.control.clone(),
        zone: mapping.zone.clone(),
        modifiers: mapping.modifiers.clone(),
    };
    surfaces.learned(call).map(forget).collect()
}

/// What `surfaces` learned for `call`, each in words: `Pedals, CC 64`.
pub(crate) fn learned_by(surfaces: &Surfaces, call: &Call) -> Vec<String> {
    let words = |(surface, mapping): (&control_surface::Surface, &control_surface::Mapping)| {
        format!("{}, {}", surface.name, learn::control_words(&mapping.control))
    };
    surfaces.learned(call).map(words).collect()
}

/// The actions `what` is for strip `id`'s `control`.
fn asked(surfaces: &Surfaces, id: StripId, control: Control, what: Learn) -> Vec<SurfaceAction> {
    let Some(target) = target(id, control) else { return Vec::new() };
    match what {
        Learn::Start => vec![SurfaceAction::LearnControl {
            surface: None,
            target,
            guard: Guard::Once,
        }],
        Learn::Cancel => vec![SurfaceAction::CancelLearn {}],
        Learn::Forget => target.call().map_or_else(Vec::new, |call| forgotten(surfaces, call)),
    }
}

/// The mixer's [`LearnHost`], where there's an engine here to hear with.
pub fn use_learning(screen: &Screen) {
    let mut waiting = use_signal(|| None::<String>);
    let surfaces = |screen: &Screen| {
        let hub = screen.platform.hub.as_ref()?;
        Some(hub.borrow().engine().control_surfaces())
    };
    let asking = screen.clone();
    let has = use_callback(move |(id, control)| {
        let now = surfaces(&asking);
        now.map_or_else(Learned::default, |now| learned(&now, id, control))
    });
    let running = screen.clone();
    let ask = use_callback(move |(id, control, what)| {
        let Some(now) = surfaces(&running) else { return };
        let mut refused = running.refused;
        for action in asked(&now, id, control, what) {
            if let Err(why) = running.run_on_engine(action.into()) {
                refused.set(Some(why.to_string()));
                return;
            }
        }
        if what != Learn::Start {
            waiting.set(
                surfaces(&running)
                    .filter(|now| now.learning().is_some())
                    .and_then(|_| waiting.peek().clone()),
            );
            return;
        }
        waiting.set(Some(learn::words(&running.project.peek(), id, control)));
        let looking = running.clone();
        // Until one's moved, or it's stopped, here or elsewhere.
        spawn(async move {
            while waiting.peek().is_some() {
                futures_timer::Delay::new(LOOK).await;
                if surfaces(&looking).is_none_or(|now| now.learning().is_none()) {
                    waiting.set(None);
                }
            }
        });
    });
    let hears = screen.platform.hub.is_some();
    use_hook(|| {
        if hears {
            provide_context(LearnHost {
                learned: has,
                ask,
                waiting: waiting.into(),
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use control_surface::{Control as Knob, ControlKind, Takeover, Wire};

    /// Learned from the menu, a control says whose it is; picked again,
    /// it's nobody's.
    #[test]
    fn a_strips_control_is_learned_and_forgotten() {
        let kick = StripId::Track(track::TrackId(1));
        let apply = |surfaces: &Surfaces, action| surfaces.apply(&action, &actions::is_action).expect("allowed");
        let desk = knobs("knobs");
        let mut surfaces = apply(&Surfaces::default(), SurfaceAction::AddSurface { surface: desk });
        for (at, (_, control)) in mixer_view_model::learn::LEARNED.into_iter().enumerate() {
            let start = asked(&surfaces, kick, control, Learn::Start);
            for action in start {
                surfaces = apply(&surfaces, action);
            }
            assert!(learned(&surfaces, kick, control).waiting, "{control:?}");
            let moved = Knob {
                id: format!("cc1.{at}"),
                kind: match control {
                    Control::Fader | Control::Pan => ControlKind::Knob,
                    _ => ControlKind::Button,
                },
                strip: None,
                takeover: Takeover::Pickup,
            };
            let heard = SurfaceAction::HearControl {
                surface: "knobs".into(),
                control: moved,
            };
            surfaces = apply(&surfaces, heard);
            let now = learned(&surfaces, kick, control);
            assert_eq!((now.waiting, now.by), (false, vec![format!("Knobs, CC {at}")]));
            assert_eq!(
                learned(&surfaces, StripId::MASTER, control),
                Learned::default(),
                "that strip's only"
            );
        }
        for action in asked(&surfaces, kick, Control::Pan, Learn::Forget) {
            surfaces = apply(&surfaces, action);
        }
        assert!(learned(&surfaces, kick, Control::Pan).by.is_empty());
        assert_eq!(learned(&surfaces, kick, Control::Fader).by.len(), 1);
        assert!(asked(&surfaces, kick, Control::Name, Learn::Start).is_empty());
    }

    fn knobs(id: &str) -> control_surface::Surface {
        control_surface::Surface {
            id: id.into(),
            name: "Knobs".into(),
            wire: Wire::Midi,
            ..serde_json::from_value(serde_json::json!({"id": id, "name": "Knobs", "controls": [], "bank_size": 8})).expect("a surface")
        }
    }
}
