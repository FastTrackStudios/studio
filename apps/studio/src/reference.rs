//! The master's loudness beside its strip, and the mix against the song's
//! reference: the reference measured once, off the window's thread, then
//! brought to the mix's loudness over the parts of the song the mix was
//! heard in, each time it's switched to.

use dioxus::prelude::*;
use mixer_view_model::loudness::History;
use reference_compare::ReferenceAction;

use crate::screen::Screen;

/// How often a measurement still going is looked at.
const LOOK: std::time::Duration = std::time::Duration::from_millis(100);

/// The master's loudness column of the mixer, the song `length` seconds.
#[component]
pub(crate) fn LoudnessHere(length: ReadSignal<f64>) -> Element {
    let screen: Screen = use_context();
    let (project, transport, compared) = (screen.project, screen.transport, screen.compared);
    let playing = use_memo(move || transport.read().playing);
    let mut history = use_signal(History::default);
    // Measured afresh, asked here or anywhere, another song's too.
    let afresh = screen.measured_afresh;
    use_effect(move || {
        let _asked = afresh();
        if !history.peek().is_empty() {
            history.write().clear();
        }
    });
    let track = use_memo(move || compared.read().track);
    // The reference's items and tracks: measured again when they change.
    let reference = use_memo(move || {
        let project = project.read();
        let tracks = reference_compare::tracks(&project, track());
        let items: Vec<item::Item> = project
            .items
            .all()
            .iter()
            .filter(|item| tracks.contains(&item.track))
            .cloned()
            .collect();
        let gains: Vec<(f64, f64)> = tracks
            .iter()
            .map(|id| (reference_compare::faders(&project, *id), project.mixer.strip(*id).trim))
            .collect();
        (!items.is_empty()).then_some((items, gains))
    });
    // Measured once some of the mix has been heard: there's something to match.
    let wanted = use_memo(move || !history.read().is_empty());
    let hub = screen.platform.hub.clone();
    let known = use_resource(move || {
        let (asked, engine) = (
            reference.read().is_some() && wanted(),
            hub.as_ref().map(|hub| hub.borrow().engine().clone()),
        );
        let track = track();
        async move {
            let engine = engine.filter(|_| asked)?;
            let (tell, told) = std::sync::mpsc::channel();
            std::thread::Builder::new()
                .name("reference-loudness".into())
                .spawn(move || drop(tell.send(engine.reference_loudness(track))))
                .ok()?;
            loop {
                match told.try_recv() {
                    Ok(Ok(lufs)) => return Some(History::known(1.0, &lufs)),
                    Ok(Err(why)) => {
                        tracing::warn!(%why, "the reference wasn't measured: it's heard at its own level");
                        return None;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => futures_timer::Delay::new(LOOK).await,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => return None,
                }
            }
        }
    });
    let matching = screen.clone();
    let to_match = use_callback(move |()| {
        let db = known
            .peek()
            .as_ref()
            .and_then(Option::as_ref)
            .and_then(|known| history.peek().to_match(known));
        if let Some(db) = db {
            matching.run_action(ReferenceAction::SetLevel { db }.into());
        }
    });
    // Measured while it's already heard: matched as it's known.
    use_effect(move || {
        if known.read().as_ref().is_some_and(Option::is_some) && compared.peek().on {
            to_match.call(());
        }
    });
    let (resetting, hearing) = (screen.clone(), screen.clone());
    let set = compared();
    rsx! {
        mixer_view::MasterLoudness {
            levels: screen.levels,
            playhead: screen.playhead,
            playing,
            length,
            history,
            on_reset: move |()| resetting.run_action(mixer::MixerViewAction::ResetLoudness.into()),
            reference: reference.read().is_some().then_some((set.on, set.db)),
            on_reference: move |on: bool| {
                if on && !compared.peek().on {
                    to_match.call(());
                }
                hearing.run_action(ReferenceAction::HearReference { reference: on }.into());
            },
        }
    }
}
