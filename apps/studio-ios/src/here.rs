//! Ignition on the phone by itself, over the phone's engine (`engine`'s
//! [`PhoneEngine`], the one Listen and Play the set use): the song shown
//! loaded in it, its desk, playback and programmed show evaluated there,
//! and its lighting outlet's DMX sent to the in-process 3D stage
//! ([`StageOut`], through [`PhoneEngine::send_lights_to`]). Nothing here
//! starts an engine of its own.
//!
//! [`Screen`] is what the busk's glue (`busk`, the desktop's
//! `lights_busk` ported) asks of a window: the project, the transport, the
//! playhead, and actions run on the engine. Its signals follow the engine
//! on a 40 ms clock ([`use_here`]).

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use actions::{Action, Request};
use dioxus::prelude::*;
use project::Project as _;
use setlist::{EntryId, SetlistId};
use transport::Transport as _;

use crate::engine::PhoneEngine;

/// Who the phone's presses are by: the one person on this engine.
const BY: session::Author = session::Author::LOCAL;

/// The transport as the busk reads it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Shown {
    pub playing: bool,
}

/// The engine's DMX output on the phone: every universe the lighting
/// outlet sends written into the stage's (`lights::Stage::live`, what it
/// plays once anything arrives). No network, no rig: nothing to configure.
pub struct StageOut {
    live: stage_3d::DmxUniverses,
    last: Mutex<BTreeMap<u16, dmx_out::Levels>>,
}

impl StageOut {
    #[must_use]
    pub fn new(live: stage_3d::DmxUniverses) -> StageOut {
        StageOut { live, last: Mutex::default() }
    }
}

impl dmx_out::DmxOut for StageOut {
    fn execute(&self, _action: dmx_out::OutputAction) -> Result<(), dmx_out::OutputError> {
        Ok(())
    }

    fn outputs(&self) -> dmx_out::Outputs {
        dmx_out::Outputs::default()
    }

    fn send(&self, frame: dmx_out::Frame) {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        for (universe, levels) in frame.universes {
            self.live.write_universe(universe, &levels);
            last.insert(universe, levels);
        }
    }

    fn last_sent(&self, universe: u16) -> Option<dmx_out::Levels> {
        self.last.lock().unwrap_or_else(PoisonError::into_inner).get(&universe).copied()
    }

    fn status(&self) -> dmx_out::OutputStatus {
        dmx_out::OutputStatus { enabled: true, ..dmx_out::OutputStatus::default() }
    }
}

/// Where the engine's lights go: the stage's output once it's drawn, and
/// whether it draws them (off while linked to another machine, whose sACN
/// the stage plays instead).
#[derive(Clone, Default)]
struct Target {
    out: Arc<Mutex<Option<dmx_out::DmxOutRef>>>,
    drawn: Arc<Mutex<bool>>,
}

/// The phone's Ignition: the phone's engine, and the window's view of it.
#[derive(Clone)]
pub struct Screen {
    phone: PhoneEngine,
    target: Target,
    pub project: Signal<project::ProjectState>,
    pub transport: Signal<Shown>,
    pub playhead: Signal<f32>,
    /// Why the engine isn't there, if it didn't start.
    pub said: Signal<Option<String>>,
}

impl PartialEq for Screen {
    fn eq(&self, other: &Screen) -> bool {
        self.phone == other.phone
    }
}

impl Screen {
    /// The engine running now.
    fn running(&self) -> Option<Arc<studio_engine::Engine>> {
        self.phone.started()
    }

    /// Whether the engine is running.
    pub fn started(&self) -> bool {
        self.phone.started().is_some()
    }

    /// The engine, started if it isn't yet (a refusal kept in `said`).
    pub fn start(&self) -> bool {
        match self.phone.engine() {
            Ok(_) => {
                self.follow();
                true
            }
            Err(why) => {
                tracing::warn!(error = %why, "studio-ios: Ignition's engine didn't start");
                let mut said = self.said;
                said.set(Some(why));
                false
            }
        }
    }

    /// The engine's lights drawn into `live` (what the stage plays once
    /// anything arrives) from now on, unless the stage isn't drawing them.
    pub fn attach(&self, live: &stage_3d::DmxUniverses) {
        let had = self.target.out.lock().unwrap_or_else(PoisonError::into_inner).is_some();
        if !had {
            let out: dmx_out::DmxOutRef = Arc::new(StageOut::new(live.clone()));
            *self.target.out.lock().unwrap_or_else(PoisonError::into_inner) = Some(out);
            self.route();
        }
    }

    /// Whether the stage draws this engine's lights.
    pub fn draw(&self, on: bool) {
        let mut drawn = self.target.drawn.lock().unwrap_or_else(PoisonError::into_inner);
        if *drawn != on {
            *drawn = on;
            drop(drawn);
            self.route();
        }
    }

    /// Whether the stage draws them.
    pub fn drawn(&self) -> bool {
        *self.target.drawn.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The engine's DMX to the stage while it's drawn, else nowhere.
    fn route(&self) {
        let out = self.drawn().then(|| self.target.out.lock().unwrap_or_else(PoisonError::into_inner).clone()).flatten();
        self.phone.send_lights_to(out);
    }

    /// The engine on setlist `setlist`'s song `entry` (started for it),
    /// unless it's there or playing: Ignition busks the song shown.
    pub fn show_song(&self, setlist: &SetlistId, entry: Option<EntryId>) {
        if !self.start() {
            return;
        }
        let now = self.phone.now();
        let Some(entry) = entry else { return };
        if now.playing || (now.setlist.as_ref() == Some(setlist) && now.entry == Some(entry)) {
            return;
        }
        if let Err(why) = self.phone.load_song(setlist, entry) {
            tracing::warn!(error = %why, setlist = %setlist.0, "studio-ios: the song didn't open on the phone's engine");
        }
        self.follow();
    }

    /// The signals made to say what the engine has now, each set only
    /// when it changed: the project too (a whole copy, so only after
    /// something ran or the song changed; the clock follows the transport
    /// alone, [`Screen::follow_transport`]).
    pub fn follow(&self) {
        let Some(engine) = self.running() else { return };
        let project = engine.project.state();
        let mut shown = self.project;
        if *shown.peek() != project {
            shown.set(project);
        }
        self.follow_transport();
    }

    /// The transport and the playhead signals, set when they changed.
    pub fn follow_transport(&self) {
        let Some(engine) = self.running() else { return };
        let (state, now) = (engine.transport.state(), engine.transport.now());
        let mut transport = self.transport;
        if transport.peek().playing != state.playing {
            transport.set(Shown { playing: state.playing });
        }
        #[expect(clippy::cast_possible_truncation, reason = "a playhead in seconds")]
        let seconds = state.rate.seconds(state.position_at(now)).0 as f32;
        let mut playhead = self.playhead;
        if (*playhead.peek() - seconds).abs() > 0.000_5 {
            playhead.set(seconds);
        }
    }

    /// Any action, on the engine; a refusal logged (the phone has no line
    /// to say it on yet).
    pub fn run_action(&self, action: Action) {
        let _ = self.request(action);
    }

    /// Actions in order, each its own step.
    pub fn run_actions(&self, actions: Vec<Action>) {
        for action in actions {
            self.run_action(action);
        }
    }

    /// A read's answer.
    ///
    /// A read changes nothing, so nothing is followed: it's read from
    /// memos and while the project is borrowed (`busk::fill`), where
    /// `follow` setting the project signal panicked (already borrowed).
    pub fn read_action(&self, action: Action) -> Option<serde_json::Value> {
        let engine = self.running()?;
        let name = action.name().to_string();
        engine.run(Request { by: BY, action }).inspect_err(|why| tracing::debug!(action = %name, error = %why, "studio-ios: refused")).ok().flatten()
    }

    /// What's live on the show's desk, as the engine has it.
    pub fn desk_live(&self) -> playback::Live {
        self.read_action(Action::PlaybackRead(playback::PlaybackRead::DeskState)).and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default()
    }

    /// A press on the desk.
    ///
    /// # Errors
    /// The engine refused it (the words).
    pub fn run_playback(&self, action: playback::PlaybackAction) -> Result<(), String> {
        self.request(Action::Playback(action)).map(|_| ())
    }

    fn request(&self, action: Action) -> Result<Option<serde_json::Value>, String> {
        let Some(engine) = self.running() else { return Err("Ignition's engine isn't running".to_owned()) };
        let name = action.name().to_string();
        let done = engine.run(Request { by: BY, action }).map_err(|why| why.to_string());
        if let Err(why) = &done {
            tracing::debug!(action = %name, error = %why, "studio-ios: refused");
        }
        // What the next line of the glue reads is what this did.
        self.follow();
        done
    }
}

/// The phone's Ignition for the window over `phone`, kept from tab to tab:
/// the engine isn't started until an Ignition tab or a Play asks; once it
/// runs, the transport and playhead follow it every 40 ms (and the project
/// whenever the song loaded changes). Given as a context.
pub fn use_here(phone: PhoneEngine) -> Screen {
    let project = use_signal(project::ProjectState::default);
    let transport = use_signal(Shown::default);
    let playhead = use_signal(|| 0.0_f32);
    let said = use_signal(|| None::<String>);
    let screen = use_hook(|| {
        let target = Target { out: Arc::default(), drawn: Arc::new(Mutex::new(true)) };
        Screen { phone, target, project, transport, playhead, said }
    });
    use_context_provider(|| screen.clone());
    let following = screen.clone();
    use_future(move || {
        let screen = following.clone();
        async move {
            let mut on = None;
            loop {
                futures_timer::Delay::new(std::time::Duration::from_millis(40)).await;
                if !screen.started() {
                    continue;
                }
                screen.follow_transport();
                // Another song loaded (the set played on, a Session tab):
                // its session now.
                let now = screen.phone.now();
                let loaded = Some((now.setlist, now.entry));
                if loaded != on {
                    on = loaded;
                    screen.follow();
                }
            }
        }
    });
    screen
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use super::*;

    /// What the window hands the test once mounted.
    #[derive(Clone)]
    struct Out(Rc<RefCell<Option<Screen>>>);

    impl PartialEq for Out {
        fn eq(&self, other: &Out) -> bool {
            Rc::ptr_eq(&self.0, &other.0)
        }
    }

    #[component]
    fn Window(phone: PhoneEngine, out: Out) -> Element {
        let screen = use_here(phone);
        use_hook(|| *out.0.borrow_mut() = Some(screen.clone()));
        rsx! {}
    }

    #[test]
    fn the_phones_busk_drives_its_own_engine_and_the_stage_draws_it() {
        let root = tempfile::tempdir().expect("a folder");
        let folders = crate::library::Folders::in_root(root.path());
        std::fs::create_dir_all(&folders.songs).expect("songs");
        std::fs::create_dir_all(&folders.setlists).expect("setlists");
        let phone = PhoneEngine::new(folders, studio_engine::Output::Null);
        let out = Out(Rc::new(RefCell::new(None)));
        let vdom = VirtualDom::new_with_props(Window, WindowProps { phone, out: out.clone() });
        let mut window = headless_window::Headless::new(vdom, (402, 874), 0.0);
        window.settle(10.0);
        let screen = out.0.borrow().clone().expect("mounted");
        assert!(!screen.started(), "nothing starts until Ignition is shown");
        window.in_runtime(|| {
            assert!(screen.start(), "the engine runs on the phone: {:?}", screen.said.peek());
            // The Console's grand master, as the busk asks it, on the phone's engine.
            let busk = launcher_model::busk::Busk::default();
            let masters = launcher_model::busk::Masters { intensity: 0.5, ..launcher_model::busk::Masters::default() };
            crate::busk::drive(&screen, &busk, vec![launcher_model::busk::Drive::Masters(masters)]);
            assert!((screen.desk_live().masters.intensity - 0.5).abs() < 1e-6, "the press reached the phone's own desk");
            // The stage's output: what the engine sends is what it plays.
            let live = stage_3d::DmxUniverses::new();
            screen.attach(&live);
            let out = StageOut::new(live.clone());
            let mut levels = [0_u8; dmx_out::CHANNELS];
            levels[0] = 200;
            dmx_out::DmxOut::send(&out, dmx_out::Frame { at: 0.0, universes: vec![(1, levels)] });
            assert_eq!(live.snapshot().get(&1).map(|levels| levels[0]), Some(200), "the stage plays what the engine sends");
            // Linked elsewhere: the stage stops drawing this engine.
            assert!(screen.drawn());
            screen.draw(false);
            assert!(!screen.drawn());
        });
    }
}
