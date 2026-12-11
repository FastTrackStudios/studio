//! The Signal tab set's pages (Signal, Switches, Macros, Browser): the
//! same components desktop Home's phone layout draws (`signal-live-view`),
//! over Signal's rig run in this process, through the engine
//! (`studio_engine::rig`: Signal's native DSP on the audio thread). The
//! rig is never loaded on its own (`docs/devices-and-modes.md`): until
//! Load, the profile shows unplugged, a controller. Load starts the engine
//! with an input (the phone's microphone or an audio interface's first
//! input; the audio session set for playing and recording) and plays the
//! profile on a track of its own; Unload takes that track out again.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;

use dioxus::prelude::*;
use launcher_model::phone_page::RigPage;
use project::Project as _;
use signal_live_view::{Live, LiveRef, RigHere, RigState};
use signal_performance::{LiveRig, Profile, ProfileDocument, RigError, RigFiles};
use studio_engine::Engine;
use track::TrackId;

use crate::engine::PhoneEngine;

/// The profile Load plays: the desktop's (`studio::signal_live::PROFILE`).
pub const PROFILE: &str = "Worship Guitar";

/// The engine's input the rig hears: its first.
const CHANNEL: u32 = 0;

/// The rig loaded on the engine.
#[derive(Clone)]
struct Loaded {
    track: TrackId,
    rig: Arc<dyn LiveRig>,
    files: Arc<dyn RigFiles>,
    profile: Profile,
    starter: Profile,
    engine: Arc<Engine>,
}

/// Signal on this phone: a controller until Load, then the rig until
/// Unload. Kept with the window (a context), so it stays loaded from tab
/// to tab.
#[derive(Clone, Default)]
pub struct PhoneRig {
    loaded: Rc<RefCell<Option<Loaded>>>,
    failed: Rc<RefCell<Option<String>>>,
}

impl PartialEq for PhoneRig {
    fn eq(&self, other: &PhoneRig) -> bool {
        Rc::ptr_eq(&self.loaded, &other.loaded)
    }
}

impl PhoneRig {
    /// Load pressed: the engine given an input, the profile played on a
    /// track of its own. A failure is kept, said on the page.
    pub fn load(&self, phone: &PhoneEngine) {
        if self.loaded.borrow().is_some() {
            return;
        }
        match start(phone) {
            Ok(loaded) => {
                *self.failed.borrow_mut() = None;
                *self.loaded.borrow_mut() = Some(loaded);
            }
            Err(why) => {
                tracing::warn!(error = %why, "studio-ios: the rig didn't load");
                *self.failed.borrow_mut() = Some(why);
            }
        }
    }

    /// Unload pressed: the rig's track taken out; back to a controller.
    pub fn unload(&self) {
        let Some(loaded) = self.loaded.borrow_mut().take() else { return };
        if let Err(why) = loaded.engine.project.execute(track::TrackAction::RemoveTrack { id: loaded.track }.into()) {
            tracing::warn!(error = ?why, "studio-ios: the rig's track stayed");
        }
    }

    /// The screen: the rig loaded, editing its track's profile; else the
    /// profile unplugged.
    fn live(&self) -> (Rc<Live>, RigState) {
        match self.loaded.borrow().clone() {
            Some(loaded) => {
                let document = TrackProfile { engine: loaded.engine.clone(), track: loaded.track };
                let profile = document.profile().unwrap_or_else(|| loaded.profile.clone());
                let block = loaded.engine.device_status().config.map_or(0, |config| config.block_frames);
                let live = Live::new(loaded.rig.clone(), Rc::new(document), loaded.files.clone(), None, loaded.engine.device_name(), block, profile, loaded.starter.clone());
                (Rc::new(live), RigState::Loaded)
            }
            None => (Rc::new(Live::unplugged(unplugged_profile())), RigState::Controller { failed: self.failed.borrow().clone() }),
        }
    }
}

/// The profile Load would play, read without writing (the starter when
/// the library has none): what the controller shows.
fn unplugged_profile() -> Profile {
    let home = studio_engine::rig::home();
    std::fs::read(studio_engine::rig::profile_path(&home, PROFILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_else(|| studio_engine::rig::starter_named(&home, PROFILE))
}

fn start(phone: &PhoneEngine) -> Result<Loaded, String> {
    let engine = phone.with_inputs(1)?;
    let home = studio_engine::rig::home();
    let (path, profile) = studio_engine::rig::open_profile(&home, PROFILE);
    let (track, rig) = engine.load_profile(&profile, None, CHANNEL).map_err(|why| format!("the rig didn't build: {why}"))?;
    tracing::info!(device = %engine.device_name(), profile = %profile.name, playing = %rig.playing(), "studio-ios: signal's rig is playing");
    Ok(Loaded {
        track,
        rig,
        files: studio_engine::rig::files(&home, path),
        starter: studio_engine::rig::starter_named(&home, &profile.name),
        profile,
        engine,
    })
}

/// The profile on the rig's track, edited on the engine's project.
struct TrackProfile {
    engine: Arc<Engine>,
    track: TrackId,
}

impl ProfileDocument for TrackProfile {
    fn profile(&self) -> Option<Profile> {
        studio_engine::rig::profile_on(&self.engine.project.state(), self.track)
    }

    fn edit(&self, profile: &Profile) -> Result<(), RigError> {
        let refused = |why: String| RigError::Refused { why };
        let edit = studio_engine::rig::profile_edit(&self.engine.project.state(), self.track, profile).ok_or_else(|| refused("the track holds no rig".into()))?;
        self.engine.project.execute(project::ProjectAction::Effects(edit)).map_err(|why| refused(format!("{why:?}")))
    }
}

/// A Signal tab: its page, filling the page above the pill (desktop
/// Home's `HomeRig`).
#[component]
pub fn RigPageView(page: RigPage) -> Element {
    // Made again after each Load or Unload: the rig as it is then.
    let pressed = use_signal(|| 0_u32);
    rsx! { RigNow { key: "{pressed}", page, pressed } }
}

#[component]
fn RigNow(page: RigPage, pressed: Signal<u32>) -> Element {
    let rig: PhoneRig = use_context();
    let phone: PhoneEngine = use_context();
    let (live, state) = use_hook(|| rig.live());
    use_context_provider(|| RigHere {
        state,
        on_load: EventHandler::new(move |load: bool| {
            if load { rig.load(&phone) } else { rig.unload() }
            pressed += 1;
        }),
    });
    rsx! {
        div { "data-home-switches": "", style: "position:absolute; inset:0; display:flex; padding:12px 12px 96px; box-sizing:border-box;",
            match page {
                RigPage::Profile => rsx! { signal_live_view::SignalProfile { live: LiveRef(live.clone()) } },
                RigPage::Switches => rsx! { signal_live_view::SignalSwitches { live: LiveRef(live.clone()) } },
                RigPage::Macros => rsx! { signal_live_view::SignalMacros { live: LiveRef(live.clone()) } },
                RigPage::Browser => rsx! { signal_live_view::SignalBrowser { live: LiveRef(live.clone()) } },
            }
        }
    }
}
