//! Studio's windows in a showcase: an offline engine in the session (the
//! hub), and one real window per client ([`crate::screen::App`], every
//! panel, the dock and the keys) joined through the real session host on
//! the app's loopback carrier, each mounted headless in Blitz in its
//! showcase frame. Time is the runner's: the windows' clock, the engine's
//! offline rendering and the session's heartbeats all read the frame the
//! runner is at, never the wall.
//!
//! The words a script points with come from the views' own lists
//! ([`vocabulary`]); nothing here names what a view draws.

use song_template::SongTemplate as _;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use actions::{Action, Request};
use dioxus::prelude::*;
use headless_window::{Headless, Tree};
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use showcase_kit::{
    chrome::{self, Caption, Framed, Look},
    point::Vocabulary,
    runner::{Room, Window},
    script::Client,
};
use studio_engine::{Config, Engine, Output};
use transport::{Transport, TransportAction};

use crate::{
    hub::Hub,
    screen::{App, Platform, Screen},
    studio::{Parts, Studio, Who},
};

thread_local! {
    // layout:allow(static) the showcase's clock: the runner's frame, read by the windows through `Platform::now_ms`
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

/// The frame loop never runs on its own: the runner ticks each window.
fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// How much faster than the clip's clock the engine runs while it records.
pub const RECORDING_SPEED: f64 = 4.0;

/// Each window's size, pixels, its showcase frame included.
pub const SIZE: (u32, u32) = (1280, 800);

/// Whoever the engine is in the session.
const ENGINE: Author = Author {
    person: PersonId(0),
    device: DeviceId(1),
};

/// Every name a script can point at in Studio's window, gathered from the
/// views it shows. A view added to the window adds its list here.
pub fn vocabulary() -> Vocabulary {
    Vocabulary::new()
        .with_pairs("arrangement", timeline_view::POINTING)
        .with_pairs("chart", notation_view::POINTING)
        .with_pairs("stage", stage_view::POINTING)
        .with_pairs("cue editor", lighting_item_view::POINTING)
        .with_pairs("mixer", mixer_view::POINTING)
        .with_pairs("midi editor", midi_editor_view::POINTING)
        .with_pairs("signal", signal_view::POINTING)
        .with_pairs("home", launcher_view::POINTING)
}

/// One client's window.
pub struct ShowWindow {
    screen: Headless,
    handles: Screen,
    studio: Rc<RefCell<Studio>>,
    caption: Signal<Caption>,
    look: Look,
    words: Vocabulary,
    line: Line,
}

/// A window's line to the relay, which a script takes down.
#[derive(Clone)]
struct Line {
    over: carrier::CarrierRef,
    is_up: Arc<std::sync::atomic::AtomicBool>,
}

impl Line {
    fn is_up(&self) -> bool {
        self.is_up.load(std::sync::atomic::Ordering::Relaxed)
    }
}

impl carrier::Carrier for Line {
    fn me(&self) -> carrier::PeerId {
        self.over.me()
    }

    fn peers(&self) -> Vec<carrier::PeerId> {
        self.over.peers()
    }

    fn max_message(&self) -> usize {
        self.over.max_message()
    }

    /// Down, it's lost and nobody is told, as on a real line.
    fn send(&self, to: carrier::To, bytes: Vec<u8>) -> Result<(), carrier::CarrierError> {
        if self.is_up() { self.over.send(to, bytes) } else { Ok(()) }
    }

    fn receive(&self) -> Vec<carrier::Event> {
        let mut events = self.over.receive();
        if !self.is_up() {
            events.retain(|event| !matches!(event, carrier::Event::Received { .. }));
        }
        events
    }
}

/// The engine and every client's window in one session.
pub struct ShowRoom {
    pub engine: Arc<Engine>,
    hub: Rc<RefCell<Hub>>,
    _relay: studio_assembly::Relay,
    traffic: studio_assembly::Traffic,
    pub windows: Vec<ShowWindow>,
    /// Home's made-up library, when a window opens on Home: removed with the run.
    home: Option<std::path::PathBuf>,
    /// A frame in flight was never read (a window's copy swapped for
    /// another session's): from then on, waits are short.
    lost: std::cell::Cell<bool>,
}

/// How long everything in flight is waited for, and once a frame was lost.
const SETTLE: std::time::Duration = std::time::Duration::from_secs(10);
const SETTLE_AFTER_A_LOSS: std::time::Duration = std::time::Duration::from_millis(20);

/// An offline engine with the metronome off, holding `opens`'s project.
pub fn engine(opens: &project::ProjectState) -> Result<Arc<Engine>, String> {
    // Offline, its input hearing what it plays (a take records the mix).
    let engine = crate::start_engine(Config {
        output: Output::Offline,
        loopback: Some(audio_device::Latency {
            input_frames: 100,
            output_frames: 300,
        }),
        ..Config::default()
    })
    .map_err(|why| format!("the engine didn't start: {why}"))?;
    engine
        .transport
        .execute(TransportAction::SetMetronome { on: false })
        .map_err(|why| why.to_string())?;
    // The golden media the project reads, in a session folder of its own, so
    // the engine has them and their peaks: no item reads "Offline".
    // Every showcase engine has a session: the golden media the project
    // reads, and a loop of each instrument to drag in from the media browser.
    let files = view_fixtures::golden::files(opens);
    let library: Vec<String> = view_fixtures::golden::INSTRUMENTS
        .iter()
        .filter(|name| **name != "Click")
        .map(|name| format!("media/{name} loop.wav"))
        .collect();
    let folder = session_folder()?;
    engine
        .new_session(&folder)
        .map_err(|why| format!("no session in {}: {why}", folder.display()))?;
    // One file an instrument, each of its names a link to it.
    let originals = folder.join("media/golden");
    std::fs::create_dir_all(&originals).map_err(|why| why.to_string())?;
    for file in files.iter().chain(&library) {
        let instrument = view_fixtures::golden::instrument_of(file).expect("a golden file has an instrument");
        let original = originals.join(format!("{instrument}.wav"));
        if !original.exists() {
            let samples = view_fixtures::golden::audio(file).expect("a golden file the fixture makes");
            audio_files::write_wav_f32(&original, view_fixtures::golden::RATE, &[samples])
                .map_err(|why| format!("{}: {why}", original.display()))?;
        }
        let path = folder.join(file);
        std::fs::hard_link(&original, &path).map_err(|why| format!("{}: {why}", path.display()))?;
    }
    use project::Project as _;
    engine
        .project
        .execute_all(opens.building_actions())
        .map_err(|why| format!("the project didn't open: {why}"))?;
    live(&engine, opens, &folder)?;
    // Its tracks coloured by their names, as the engine colours a rename.
    studio_assembly::song_template(engine.project.clone(), engine.media.clone())
        .recolour(Vec::new(), true)
        .map_err(|why| format!("the tracks weren't coloured: {why}"))?;
    // Every file's peaks built before the first frame (a build reads the file
    // through; done here, the frames don't depend on when it finishes).
    for file in files.iter().chain(&library) {
        media::PeakStore::build(&*engine.peaks, media::MediaId(file.clone())).map_err(|why| format!("{file}'s peaks: {why}"))?;
    }
    Ok(Arc::new(engine))
}

/// A project with a track hearing its input always (the `live` fixture's
/// guitar): the engine's inputs hear the made-up riff in place of the
/// loopback, the made-up capture and cabinet are put in the session's
/// `media/live/`, and the preset library starts with them as the chain
/// preset "Clean rig" (saved from that track's chain, then the chain
/// cleared again), so a chain is built from empty and the rig loaded.
fn live(engine: &Engine, opens: &project::ProjectState, folder: &std::path::Path) -> Result<(), String> {
    use project::Project as _;
    let Some(track) = opens.tracks.all().iter().map(|track| track.id).find(|id| {
        let strip = opens.mixer.strip(*id);
        strip.armed && strip.monitoring == mixer::Monitoring::On && matches!(strip.input, Some(mixer::Input::Audio { .. }))
    }) else {
        return Ok(());
    };
    let rate = engine.config.rate.hz();
    engine
        .play_at_inputs(view_fixtures::live::guitar(rate))
        .map_err(|why| why.to_string())?;
    let files = folder.join("media/live");
    std::fs::create_dir_all(&files).map_err(|why| why.to_string())?;
    let (capture, cabinet) = (files.join("clean.nam"), files.join("2x12.wav"));
    std::fs::write(&capture, view_fixtures::live::capture(rate)).map_err(|why| why.to_string())?;
    std::fs::write(&cabinet, view_fixtures::live::cabinet(rate)).map_err(|why| why.to_string())?;
    let owner = effect_chains::Owner::Track(track);
    let replace = |chain| {
        project::ProjectAction::Effects(effect_chains::EffectsAction {
            owner,
            action: signal::ChainAction::ReplaceChain { chain },
        })
    };
    let rig = view_fixtures::live::clean_rig(&capture.display().to_string(), &cabinet.display().to_string());
    engine.project.execute(replace(rig)).map_err(|why| why.to_string())?;
    let save = signal::PresetAction::SaveChainPreset {
        id: signal::PresetId::new("clean-rig"),
        name: "Clean rig".into(),
        owner: signal::Owner::Track(track.0),
    };
    engine
        .run(Request {
            by: session::Author::LOCAL,
            action: Action::Presets(save),
        })
        .map_err(|why| format!("the rig wasn't kept: {why}"))?;
    engine
        .project
        .execute(replace(effect_chains::new_chain(owner)))
        .map_err(|why| why.to_string())?;
    Ok(())
}

/// A new, empty folder for one showcase run's session: under
/// `target/showcase/sessions/`, named by the process and a count, never reused.
fn session_folder() -> Result<std::path::PathBuf, String> {
    static RUNS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0); // layout:allow(static) a count of this process's runs, for a fresh folder each
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let folder = sessions().join(format!("{}-{run}", std::process::id()));
    std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    Ok(folder)
}

/// The songs of Home's made-up library, each with its chart (lyrics in
/// two): keyflow's own fixtures, made up, never anyone's real music.
const HOME_SONGS: [(&str, &str); 3] = [
    (
        "Steady Ground",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/steady-ground.kf"),
    ),
    (
        "Paper Boats",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/paper-boats.kf"),
    ),
    (
        "Harbor Lights",
        include_str!("../../../features/music/keyflow/keyflow-lang/fixtures/charts/harbor-lights.kf"),
    ),
];

/// Home's made-up library, in a fresh folder of this run's: a session for
/// each of [`HOME_SONGS`] (made by an engine of its own, so the showcase's
/// session stays open), one setlist of them, "Sunday Morning", and no
/// recent projects; opened as `engine`'s songs and setlists, with an empty
/// "Untitled" project open.
fn home_library(engine: &Engine) -> Result<crate::launcher::Places, String> {
    // A library of one's own (a copy: it's read, and Home may lock what it
    // opens), for a shot kept on this machine: `SHOWCASE_HOME_LIBRARY`,
    // its `Songs/` and `Setlists/`. Never in a committed shot.
    if let Ok(root) = std::env::var("SHOWCASE_HOME_LIBRARY") {
        let root = std::path::PathBuf::from(root);
        let (songs, setlists) = (root.join("Songs"), root.join("Setlists"));
        let folders = |name: &str| match name {
            studio_config::ENV_SONGS => Some(songs.display().to_string()),
            studio_config::ENV_SETLISTS => Some(setlists.display().to_string()),
            _ => None,
        };
        let config = studio_config::load(&folders, &studio_config::Platform::default(), &crate::library::read_file)
            .map_err(|why| why.to_string())?;
        engine.open_library(&config);
        return Ok(crate::launcher::Places {
            home: launcher_home::Places {
                songs,
                setlists,
                recent_file: None,
                presets: config.presets.clone(),
                person: None,
            },
            locks: crate::launcher::FolderLocks::default(),
            asks: std::cell::RefCell::default(),
            start: crate::launcher::Start::default(),
        });
    }
    let root = session_folder()?;
    let (songs, setlists) = (root.join("Songs"), root.join("Setlists"));
    std::fs::create_dir_all(&setlists).map_err(|why| why.to_string())?;
    let maker = crate::start_engine(Config {
        output: Output::Offline,
        ..Config::default()
    })
    .map_err(|why| format!("the engine didn't start: {why}"))?;
    for (song, chart) in HOME_SONGS {
        maker.new_session(&songs.join(song)).map_err(|why| format!("{song}: {why}"))?;
        let text = chart::ChartAction::SetChartText { text: chart.to_owned() };
        maker
            .run(Request {
                by: session::Author::LOCAL,
                action: Action::Chart(text),
            })
            .map_err(|why| format!("{song}'s chart: {why}"))?;
        maker.save().map_err(|why| format!("{song}: {why}"))?;
    }
    let set: String = std::iter::once("# Sunday Morning\n\n# Opener\n".to_owned())
        .chain(HOME_SONGS[..2].iter().map(|(song, _)| format!("../Songs/{song}\n")))
        .chain(std::iter::once(format!("\n# Response\n../Songs/{}\n", HOME_SONGS[2].0)))
        .collect();
    std::fs::write(setlists.join("Sunday Morning.setlist"), set).map_err(|why| why.to_string())?;
    let folders = |name: &str| match name {
        studio_config::ENV_SONGS => Some(songs.display().to_string()),
        studio_config::ENV_SETLISTS => Some(setlists.display().to_string()),
        _ => None,
    };
    let config =
        studio_config::load(&folders, &studio_config::Platform::default(), &crate::library::read_file).map_err(|why| why.to_string())?;
    engine.open_library(&config);
    // Sunday Morning is coming up (five days on, so Home has it next up),
    // in a made-up chapel.
    {
        use setlist::SetlistStore as _;
        let store = engine.setlist_store().ok_or("the library opened no setlists")?;
        let sunday = store
            .setlists()
            .setlists()
            .find(|set| set.name == "Sunday Morning")
            .map(|set| set.id.clone())
            .ok_or("no Sunday Morning")?;
        let today = launcher_model::days_of(launcher_home::today());
        let details = setlist::Details {
            kind: setlist::Kind::Service,
            date: Some(launcher_model::date_of(today + 5)),
            starts: Some(setlist::TimeOfDay { hour: 9, minute: 30 }),
            call: Some(setlist::TimeOfDay { hour: 8, minute: 15 }),
            venue: "Chapel".into(),
            notes: "Bring the capo for Paper Boats.".into(),
            ..setlist::Details::default()
        };
        let set = setlist::SetlistAction::SetDetails { setlist: sunday, details };
        engine
            .run(Request {
                by: session::Author::LOCAL,
                action: Action::Setlist(set),
            })
            .map_err(|why| format!("Sunday Morning's details: {why}"))?;
    }
    // The project open is a person's: "Untitled" in a projects folder of
    // the library's, not the run's scratch folder (named by the process).
    let scratch = engine.session_folder();
    engine
        .new_session(&root.join("Projects").join("Untitled"))
        .map_err(|why| format!("Untitled: {why}"))?;
    if let Some(scratch) = scratch {
        // Best effort: a folder left behind is only disk.
        let _ = std::fs::remove_dir_all(scratch);
    }
    Ok(crate::launcher::Places {
        home: launcher_home::Places {
            songs,
            setlists,
            recent_file: Some(root.join(launcher_home::RECENT_FILE)),
            presets: config.presets.clone(),
            person: None,
        },
        locks: crate::launcher::FolderLocks::default(),
        asks: std::cell::RefCell::default(),
        start: crate::launcher::Start::default(),
    })
}

/// Where a window's caption signal is put once its root has made it.
#[derive(Clone, Default)]
struct CaptionSlot(Rc<RefCell<Option<Signal<Caption>>>>);

#[component]
fn Shown() -> Element {
    let look: Look = use_context();
    let slot: CaptionSlot = use_context();
    let caption = use_context_provider(|| Signal::new(Caption::default()));
    slot.0.borrow_mut().replace(caption);
    rsx! {
        Framed { look, App {} }
    }
}

impl ShowRoom {
    /// `engine` in a session on the loopback carrier, and a window for each of `clients`.
    pub fn open(engine: Arc<Engine>, clients: &[Client]) -> Result<ShowRoom, String> {
        NOW_MS.with(|now| now.set(0.0));
        let traffic = studio_assembly::Traffic::default();
        let relay = studio_assembly::host_counted(traffic.clone()).map_err(|why| format!("no relay on 127.0.0.1: {why}"))?;
        let invite = carrier::Invite(relay.addr().to_string());
        let hub_carrier = studio_assembly::join_counted(relay.addr(), ENGINE.peer(), traffic.clone())
            .map_err(|why| format!("the relay refused the engine: {why}"))?;
        let hub = Rc::new(RefCell::new(Hub::new(engine.clone(), hub_carrier, invite.clone())));
        // A window on Home has Home's places: a made-up library of its own.
        let places = if clients.iter().any(|client| client.screenset == crate::launcher::LAUNCHER) {
            Some(Rc::new(home_library(&engine)?))
        } else {
            None
        };
        let home = places
            .as_ref()
            .and_then(|places| places.songs.parent().map(std::path::Path::to_path_buf));
        let mut room = ShowRoom {
            engine: engine.clone(),
            hub: hub.clone(),
            _relay: relay,
            traffic,
            windows: Vec::new(),
            home,
            lost: std::cell::Cell::new(false),
        };
        let (mut studios, mut lines) = (Vec::new(), Vec::new());
        for (n, client) in clients.iter().enumerate() {
            let author = Author {
                person: PersonId(n as u64 + 1),
                device: DeviceId(101 + n as u64),
            };
            let copy = studio_assembly::copy(author.peer());
            let line = Line {
                over: room_carrier(&room, author.peer())?,
                is_up: Arc::new((client.late != Some(true)).into()),
            };
            let parts = Parts {
                project: copy.project,
                shared: copy.shared,
                carrier: Arc::new(line.clone()),
                invite: invite.clone(),
                transport: engine.transport.clone(),
            };
            let who = Who {
                author,
                name: client.name.clone(),
                role: if client.leads == Some(true) { Role::Leader } else { Role::Member },
                device: DeviceKind::Desktop,
            };
            let studio = Rc::new(RefCell::new(Studio::new(who, parts, 0.0)));
            studio.borrow_mut().set_recorder(engine.clone());
            studios.push(studio);
            lines.push(line);
        }
        // Another session the engine opens (a new project, a setlist's
        // song): each window follows it, back in on a carrier of its own.
        {
            let (addr, traffic, invite) = (room._relay.addr(), room.traffic.clone(), invite.clone());
            let mut hub = hub.borrow_mut();
            hub.rejoin_with(Box::new(move |peer| {
                studio_assembly::join_counted(addr, peer, traffic.clone())
                    .map(|carrier| (carrier, invite.clone()))
                    .map_err(|why| format!("rejoining the relay: {why}"))
            }));
            for studio in &studios {
                hub.add_window(studio.clone(), crate::hub::Reads::InPlace);
            }
        }
        room.pump();
        for ((client, studio), line) in clients.iter().zip(studios).zip(lines) {
            let look = chrome::look(&client.theme)
                .ok_or_else(|| format!("no theme named {} (the looks: studio, ableton, pro-tools)", client.theme))?;
            // The window opens in the workspace's theme: the client's pack's,
            // or the run stops and says the pack isn't here.
            let themes = chrome::themes_folder();
            chrome::load(&look, themes.as_deref())?;
            let theme = workspace::ThemeChoice {
                pack: look.pack.into(),
                theme: Some(look.theme.into()),
            };
            let author = studio.borrow().who().author;
            studio
                .borrow_mut()
                .execute(
                    Request {
                        by: author,
                        action: workspace::WorkspaceAction::SetTheme { theme: Some(theme) }.into(),
                    },
                    0.0,
                )
                .map_err(|why| why.to_string())?;
            let platform = Platform {
                kind: "headless",
                studio: studio.clone(),
                // One engine in this process, every window on it: its peaks
                // (waveforms) and meters for all; its frame work is the same
                // for the same clock, so taking it in each window is harmless.
                hub: Some(hub.clone()),
                now_ms,
                next_frame: never,
                screen: Rc::new(RefCell::new(None)),
                screenset: client.screenset.clone(),
                presents: false,
                keeps_time: true,
                themes,
                control: None,
                keymaps: None,
                home: places.clone().filter(|_| client.screenset == crate::launcher::LAUNCHER),
            };
            let slot = platform.screen.clone();
            let captions = CaptionSlot::default();
            let size = (client.width.unwrap_or(SIZE.0), client.height.unwrap_or(SIZE.1));
            let vdom = VirtualDom::new(Shown)
                .with_root_context(platform)
                .with_root_context(look)
                .with_root_context(captions.clone())
                .with_root_context(crate::screen::WindowSize(size.0, size.1));
            let mut screen = Headless::new(vdom, size, 0.0);
            // One frame drawn, as the window draws it: the arrangement's
            // canvas learns its size there and tells its view.
            screen.frame_cost(0.0);
            screen.settle(0.0);
            let caption = (*captions.0.borrow()).ok_or("the window didn't make its caption")?;
            let handles = slot.borrow().clone().ok_or("the window didn't build its screen")?;
            room.windows.push(ShowWindow {
                screen,
                handles,
                studio,
                caption,
                look,
                words: vocabulary(),
                line,
            });
        }
        room.pump();
        Ok(room)
    }

    /// Hand every frame on until nobody has anything left to take in.
    pub fn pump(&mut self) {
        let now = now_ms();
        for _ in 0..64 {
            self.settle();
            let work = |arrived: session_link::link::Arrived| arrived.frames + arrived.joined.len();
            let mut round = work(self.hub.borrow_mut().receive(now));
            for window in &self.windows {
                round += work(window.studio.borrow_mut().receive(now));
            }
            self.settle();
            if round == 0 {
                return;
            }
        }
    }

    /// Until everything in flight has arrived. A frame written to a
    /// window's copy that has gone (a new project or a setlist's song
    /// followed) is never read, so the counts never meet again: that's
    /// allowed once a window has followed, and waits are short from then.
    fn settle(&self) {
        let followed = self.hub.borrow().rejoined();
        let bound = if self.lost.get() { SETTLE_AFTER_A_LOSS } else { SETTLE };
        if !self.traffic.settle(bound) {
            assert!(followed, "everything in flight arrived");
            self.lost.set(true);
        }
    }

    /// Every client's copy of the project, as text: equal when they've converged.
    pub fn projects(&self) -> Vec<project::ProjectState> {
        self.windows.iter().map(|w| w.studio.borrow().project()).collect()
    }
}

fn room_carrier(room: &ShowRoom, peer: u64) -> Result<carrier::CarrierRef, String> {
    studio_assembly::join_counted(room._relay.addr(), peer, room.traffic.clone()).map_err(|why| format!("the relay refused a peer: {why}"))
}

/// Where the showcase's sessions are made.
fn sessions() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/showcase/sessions")
}

/// A run's session folder (its media, its recordings) goes with the run:
/// only one the showcase made, under [`sessions`].
impl Drop for ShowRoom {
    fn drop(&mut self) {
        let made_here = |folder: &std::path::PathBuf| match (folder.canonicalize(), sessions().canonicalize()) {
            (Ok(folder), Ok(sessions)) => folder.starts_with(sessions),
            _ => false,
        };
        if let Some(folder) = self.engine.session_folder().filter(made_here) {
            // Best effort: a folder left behind is only disk.
            let _ = std::fs::remove_dir_all(folder);
        }
        if let Some(folder) = self.home.as_ref().filter(|folder| made_here(folder)) {
            // Best effort, as above.
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

impl Room for ShowRoom {
    fn windows(&mut self) -> Vec<&mut dyn Window> {
        self.windows.iter_mut().map(|w| w as &mut dyn Window).collect()
    }

    fn advance(&mut self, now: f64) {
        NOW_MS.with(|clock| clock.set(now));
        // The fast recording service: while the engine records, it renders
        // RECORDING_SPEED seconds a second of the clip.
        let speed = if self.engine.recorder_state().recording() {
            RECORDING_SPEED
        } else {
            1.0
        };
        self.hub.borrow_mut().set_speed(speed);
        // Everything said since the last frame arrives before anyone's frame.
        self.pump();
        for window in &mut self.windows {
            let handles = window.handles.clone();
            window.screen.in_runtime(|| handles.tick());
            window.screen.settle(now);
        }
        self.pump();
        for window in &mut self.windows {
            let handles = window.handles.clone();
            window.screen.in_runtime(|| handles.redraw());
            window.screen.settle(now);
        }
    }
}

impl Window for ShowWindow {
    fn screen(&mut self) -> &mut Headless {
        &mut self.screen
    }

    fn tree(&mut self) -> Tree {
        let tree = self.screen.tree();
        // What the arrangement's, the mixer's and the MIDI editor's
        // canvases draw, as anchors.
        [
            self.handles.geometry.borrow().clone(),
            self.handles.mixer_geometry.borrow().clone(),
            self.handles.midi_geometry.borrow().clone(),
        ]
        .into_iter()
        .flatten()
        .fold(tree, |tree, geometry| {
            headless_window::with_anchors(tree, &geometry, self.screen.size())
        })
    }

    fn vocabulary(&self) -> &Vocabulary {
        &self.words
    }

    fn action(&mut self, name: &str, args: &str, now: f64) -> Result<(), String> {
        let args: serde_json::Value = serde_json::from_str(args).map_err(|why| format!("the arguments aren't JSON: {why}"))?;
        let mut call = match args {
            serde_json::Value::Object(map) => map,
            _ => return Err("the arguments are a JSON object".into()),
        };
        call.insert("action".into(), serde_json::Value::String(name.into()));
        let body: action_call::Value = serde_json::from_value(serde_json::Value::Object(call)).map_err(|why| why.to_string())?;
        let action = Action::from_value(body).map_err(|why| why.to_string())?;
        let by = self.studio.borrow().who().author;
        let done = self
            .studio
            .borrow_mut()
            .execute(Request { by, action }, now)
            .map(drop)
            .map_err(|why| why.to_string());
        let handles = self.handles.clone();
        self.screen.in_runtime(|| handles.redraw());
        self.screen.settle(now);
        done
    }

    fn line(&mut self, up: bool) -> Result<(), String> {
        self.line.is_up.store(up, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }

    fn screensets(&self) -> Vec<(String, Option<u8>)> {
        self.studio
            .borrow()
            .workspace()
            .screensets()
            .iter()
            .filter(|set| crate::screen::holds(&set.name).is_some())
            .map(|set| (set.name.clone(), set.slot))
            .collect()
    }

    fn screenset(&self) -> String {
        self.handles.screenset().unwrap_or_default()
    }

    fn caption(&mut self, caption: Caption) {
        let mut signal = self.caption;
        if *signal.peek() != caption {
            self.screen.in_runtime(|| signal.set(caption));
        }
    }

    fn state(&self) -> [String; 3] {
        let studio = self.studio.borrow();
        let timeline = studio.timeline();
        [
            format!("{:?}", studio.project()),
            // This person's presence, and what's drawn selected that only a
            // panel holds (the MIDI editor's notes; the chart's selection,
            // caret and what's typed: its tool's marks, and its status line).
            format!(
                "{:?} {:?}",
                timeline.presence,
                self.screen
                    .tree()
                    .elements
                    .iter()
                    .filter(|e| {
                        (e.attr("data-selected") == Some("true") && e.attr("data-note").is_some())
                            || e.attr("data-tool").is_some()
                            || e.attr("data-notation-status").is_some()
                    })
                    .map(|e| (e.attrs.clone(), e.rect))
                    .collect::<Vec<_>>()
            ),
            // The view, and the room's state the window shows: the transport's
            // buttons (playing, looping, recording, armed), the cue taken by
            // hand as the cue editor shows it, the block the chain editor
            // has open and the presets it lists (the engine's library).
            format!(
                "{:?}{:?}{:?}{:?}",
                timeline.view,
                studio.workspace().active().map(|set| &set.name),
                self.handles.transport.peek(),
                self.screen
                    .tree()
                    .elements
                    .iter()
                    .filter_map(|e| e
                        .attr("data-hand-cue")
                        .or_else(|| e.attr("data-signal-selected"))
                        .or_else(|| e.attr("data-preset-named"))
                        .map(str::to_owned))
                    .collect::<Vec<_>>()
            ),
        ]
    }

    fn take_refusal(&mut self) -> Option<String> {
        let mut refused = self.handles.refused;
        let taken = refused.peek().clone();
        if taken.is_some() {
            self.screen.in_runtime(|| refused.set(None));
        }
        taken
    }

    fn accent(&self) -> [u8; 3] {
        let (r, g, b) = self.look.accent;
        [r, g, b]
    }
}
