//! The golden bench: the golden session (`golden-session`'s fixture) opened
//! as the app opens it, in the app's real window ([`crate::screen::App`],
//! every panel) mounted headless in Blitz at the owner's display size, driven
//! through a fixed script of wheel turns (scroll, zoom, the rows' zoom, a
//! mixer scroll) while it plays, every frame timed.
//!
//! A frame here is what the window's shell does for one: the screen's tick
//! (the engine's frames taken in, the playhead, the meters), the input
//! handled, what's due run (handlers, renders), layout (`resolve`), and the
//! page and its widgets painted into vello on this machine's GPU, offscreen
//! (`encode`: the window's own figure of that name, the canvases' textures
//! rasterized in it), then rendered on the GPU (`gpu`: vello's render; the
//! read back of the pixels the offscreen renderer makes, which the window
//! doesn't, is measured once on an empty frame and taken off).
//!
//! Nothing reads the wall clock but the timing: the window's clock steps a
//! display frame at a time.

use std::{cell::RefCell, path::Path, rc::Rc, sync::Arc, time::Instant};

use actions::Request;
use carrier::ConnectionAction;
use dioxus::prelude::*;
use headless_window::Headless;
use session::{Author, DeviceId, DeviceKind, PersonId, Role};
use studio_engine::{Config, Output};
use transport::{Transport as _, TransportAction};

use crate::{
    hub::Hub,
    meter::Perf,
    screen::{App, Platform, WindowSize},
    studio::{Parts, Studio, Who},
};

thread_local! {
    // layout:allow(static) the bench's clock: the frame it is at, read by the window through `Platform::now_ms`
    static NOW_MS: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

fn now_ms() -> f64 {
    NOW_MS.with(std::cell::Cell::get)
}

fn never() -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>> {
    Box::pin(std::future::pending())
}

/// What the bench is asked for.
#[derive(Debug, Clone)]
pub struct Options {
    /// The window, pixels.
    pub size: (u32, u32),
    /// The display's refresh rate: the clock's step and the long-frame line.
    pub hz: f64,
    /// Screensets, in order, each driven through the whole script.
    pub screensets: Vec<String>,
    /// How many times the script runs in each.
    pub rounds: u32,
    /// Instead of the script: a razor drag and a solo, each timed, and
    /// pictures of the drag written here ([`probe`]).
    pub probe: Option<std::path::PathBuf>,
    /// The session opened as the one song of a setlist, so the setlist's
    /// bar is drawn at the window's top and follows the playhead: what the
    /// bar costs the arrangement, against a run without it.
    pub setlist: bool,
}

impl Default for Options {
    fn default() -> Options {
        Options {
            size: (5120, 1440),
            hz: 120.0,
            screensets: vec!["Session".into(), "Mix".into()],
            rounds: 1,
            probe: None,
            setlist: false,
        }
    }
}

/// One step of the script: a wheel turn somewhere, then frames.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// `lines` of the wheel over the arrangement's lanes, keys held.
    Lanes { lines: f64, ctrl: bool, alt: bool, shift: bool },
    /// The same, its row in the table named.
    Named(&'static str, f64, bool, bool, bool),
    /// A middle-button drag across the lanes (the pan, as a person makes
    /// one), `px` a frame, turning back every `turn` frames: its row named.
    Pan(&'static str, f32, u32),
    /// `lines` of the wheel over the mixer.
    Mixer { lines: f64 },
    /// Frames with nothing done: the playhead moving alone.
    Idle,
}

impl Step {
    fn name(self) -> &'static str {
        match self {
            Step::Named(name, ..) | Step::Pan(name, ..) => name,
            Step::Lanes { ctrl: true, .. } => "zoom",
            Step::Lanes { alt: true, .. } => "rows zoom",
            Step::Lanes { shift: true, .. } => "scroll across",
            Step::Lanes { .. } => "scroll",
            Step::Mixer { .. } => "mixer scroll",
            Step::Idle => "playing",
        }
    }
}

/// The fixed script: each phase is (step, frames), one wheel notch a frame.
fn script(arrangement: bool, mixer: bool) -> Vec<(Step, u32)> {
    let lanes = |lines, ctrl, alt, shift| Step::Lanes { lines, ctrl, alt, shift };
    let mut steps = vec![(Step::Idle, 60)];
    if arrangement {
        steps.extend([
            (lanes(1.0, false, false, false), 60),
            (lanes(-1.0, false, false, false), 60),
            (lanes(1.0, false, false, true), 40),
            (lanes(-1.0, true, false, false), 30),
            (lanes(1.0, true, false, false), 50),
            (lanes(-1.0, true, false, false), 20),
            (lanes(-1.0, false, true, false), 15),
            (lanes(1.0, false, true, false), 25),
            (lanes(-1.0, false, true, false), 10),
            (lanes(1.0, false, false, false), 40),
            (Step::Idle, 60),
            // Deep: out to the whole song, far in, across while far in, out.
            (Step::Named("zoom out to the song", 1.0, true, false, false), 30),
            (Step::Named("zoom in deep", -1.0, true, false, false), 60),
            (Step::Named("scroll across deep", 1.0, false, false, true), 60),
            (Step::Named("zoom out from deep", 1.0, true, false, false), 40),
            (Step::Idle, 30),
            // Panned left and right fast, held with the middle button: at a
            // working zoom, then far in.
            (Step::Named("zoom in to work", -1.0, true, false, false), 12),
            (Step::Pan("pan fast", 300.0, 8), 240),
            (Step::Named("zoom in further", -1.0, true, false, false), 16),
            (Step::Pan("pan fast deep", 300.0, 8), 240),
            (Step::Idle, 30),
        ]);
    }
    if mixer {
        steps.push((Step::Mixer { lines: 1.0 }, 60));
        steps.push((Step::Mixer { lines: -1.0 }, 60));
    }
    steps
}

/// One frame's times, milliseconds.
#[derive(Debug, Clone, Copy, Default)]
pub struct Frame {
    pub total: f64,
    pub tick: f64,
    /// The input handled (a wheel turn, its handlers and the renders it
    /// caused), when the step has one.
    pub input: f64,
    pub work: f64,
    pub resolve: f64,
    pub encode: f64,
    pub gpu: f64,
}

/// One frame drawn as the window draws it, on the GPU: what's due run, the
/// page laid out, painted into vello (timed: `encode`) and rendered.
fn gpu_frame(
    window: &mut Headless,
    renderer: &mut anyrender_vello::VelloImageRenderer,
    pixels: &mut Vec<u8>,
    now: f64,
) -> (f64, f64, f64, f64) {
    use anyrender::ImageRenderer as _;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    let (work, resolve) = {
        let _span = tracing::info_span!("bench.prepare").entered();
        window.prepare(now)
    };
    let mut encode = std::time::Duration::ZERO;
    let started = Instant::now();
    let gpu_span = tracing::info_span!("bench.render").entered();
    renderer.render_to_vec(
        |painter| {
            let _span = tracing::info_span!("bench.encode").entered();
            let at = Instant::now();
            window.paint_into(painter);
            encode = at.elapsed();
        },
        pixels,
    );
    drop(gpu_span);
    let gpu = started.elapsed().saturating_sub(encode);
    (ms(work), ms(resolve), ms(encode), ms(gpu))
}

/// What a run measured, by screenset and step.
#[derive(Debug, Default)]
pub struct Run {
    pub frames: Vec<(String, &'static str, Frame)>,
    /// The window's own once-a-second reports, as they came.
    pub reports: Vec<(String, Perf)>,
    pub opened_ms: f64,
    pub tracks: usize,
    pub items: usize,
    /// The offscreen renderer's read back of an empty frame, milliseconds:
    /// taken off each frame's `gpu` and total.
    pub readback_ms: f64,
    /// What the arrangement's canvas did in each phase: by screenset and step.
    pub phases: Vec<(String, &'static str, timeline_view::ArrangementReport)>,
    /// What a probe found, a line each.
    pub notes: Vec<String>,
}

/// Copy the fixture's session and peaks into `into/<its session's name>` (the name it
/// must open under), fresh.
pub fn stage(fixture: &Path, into: &Path) -> Result<std::path::PathBuf, String> {
    // The fixture's session file (the golden session's, or another's: the
    // orchestra's), its copy in a folder named for it, its peaks if it has any.
    let session = std::fs::read_dir(fixture)
        .map_err(|why| format!("{}: {why}", fixture.display()))?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| path.extension().is_some_and(|ext| ext == "session"))
        .ok_or_else(|| format!("{}: no .session file", fixture.display()))?;
    let name = session
        .file_stem()
        .map_or_else(|| "session".to_owned(), |stem| stem.to_string_lossy().into_owned());
    let folder = into.join(&name);
    if folder.exists() {
        // Only ever the bench's own copy, under the target folder it was given.
        std::fs::remove_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    }
    std::fs::create_dir_all(&folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    std::fs::copy(&session, folder.join(session.file_name().unwrap_or_default())).map_err(|why| format!("the session: {why}"))?;
    if fixture.join("Peaks").is_dir() {
        copy_tree(&fixture.join("Peaks"), &folder.join("Peaks"))?;
    }
    Ok(folder)
}

fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|why| format!("{}: {why}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|why| format!("{}: {why}", from.display()))? {
        let entry = entry.map_err(|why| why.to_string())?;
        let path = entry.path();
        if path.is_dir() {
            copy_tree(&path, &to.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).map_err(|why| format!("{}: {why}", path.display()))?;
        }
    }
    Ok(())
}

/// Open `folder` as the app does and drive the script, `options`'s way.
/// `folder`'s session as the one song of a setlist (its library the
/// folder's parent, the setlist written beside it), opened through the hub
/// as the app opens one.
fn open_as_a_setlist(engine: &studio_engine::Engine, hub: &mut Hub, folder: &Path) -> Result<(), String> {
    use setlist::SetlistStore as _;
    let songs = folder.parent().ok_or("a session folder in a folder")?;
    let env = |name: &str| match name {
        studio_config::ENV_SONGS => Some(songs.display().to_string()),
        studio_config::ENV_SETLISTS => Some(songs.join("Setlists").display().to_string()),
        _ => None,
    };
    let platform = studio_config::Platform {
        config_dir: None,
        data_dir: Some(songs.to_path_buf()),
        home_dir: None,
    };
    let config = studio_config::load(&env, &platform, &|_| Ok(None)).map_err(|why| why.to_string())?;
    engine.open_library(&config);
    let store = engine.setlist_store().ok_or("no setlist store")?;
    let id = setlist::SetlistId("bench".into());
    if store.setlists().get(&id).is_some() {
        store
            .execute(setlist::SetlistAction::DeleteSetlist { setlist: id.clone() })
            .map_err(|why| why.to_string())?;
    }
    store
        .execute(setlist::SetlistAction::CreateSetlist {
            id: id.clone(),
            name: "Bench".into(),
            details: setlist::Details::default(),
        })
        .map_err(|why| why.to_string())?;
    let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let song = song::SongId::from_title(&name).ok_or("a song's id")?;
    store
        .execute(setlist::SetlistAction::AddEntry {
            setlist: id.clone(),
            piece: setlist::Piece::song(song, &name),
            at: None,
        })
        .map_err(|why| why.to_string())?;
    hub.perform(setlist::PerformAction::OpenSetlist { setlist: id, from: None }, now_ms())
}

pub fn run(folder: &Path, options: &Options) -> Result<Run, String> {
    NOW_MS.with(|now| now.set(0.0));
    let opening = Instant::now();
    let engine = crate::start_engine(Config {
        output: Output::Offline,
        capacity: 8192,
        ..Config::default()
    })
    .map_err(|why| format!("the engine: {why}"))?;
    engine
        .transport
        .execute(TransportAction::SetMetronome { on: false })
        .map_err(|why| why.to_string())?;
    let network = studio_assembly::local_network()?;
    engine.set_session_network(network.network());
    engine.open(folder).map_err(|why| format!("{}: {why}", folder.display()))?;
    let engine = Arc::new(engine);
    let status = engine
        .run(Request {
            by: Author::LOCAL,
            action: ConnectionAction::Share.into(),
        })
        .map_err(|why| format!("the session: {why}"))?;
    let invite = carrier::Invite(
        status
            .as_ref()
            .and_then(|status| status["invite"].as_str())
            .ok_or("sharing gave no invite")?
            .to_owned(),
    );
    let hub = Rc::new(RefCell::new(Hub::alone(engine.clone())));
    if options.setlist {
        open_as_a_setlist(&engine, &mut hub.borrow_mut(), folder)?;
    }
    let author = Author {
        person: PersonId(1),
        device: DeviceId(101),
    };
    let copy = studio_assembly::copy(author.peer());
    let parts = Parts {
        project: copy.project,
        shared: copy.shared,
        carrier: network
            .network()
            .connect(&invite, carrier::PeerId(author.peer()))
            .map_err(|why| format!("joining: {why}"))?,
        invite,
        transport: engine.transport.clone(),
    };
    let who = Who {
        author,
        name: "You".into(),
        role: Role::Member,
        device: DeviceKind::Desktop,
    };
    let studio = Rc::new(RefCell::new(Studio::new(who, parts, 0.0)));
    let mut result = Run::default();
    let step_ms = 1000.0 / options.hz;
    for screenset in &options.screensets {
        let platform = Platform {
            kind: "headless",
            studio: studio.clone(),
            hub: Some(hub.clone()),
            now_ms,
            next_frame: never,
            screen: Rc::new(RefCell::new(None)),
            screenset: screenset.clone(),
            presents: false,
            keeps_time: true,
            themes: None,
            keymaps: None,
            control: None,
            home: None,
        };
        let slot = platform.screen.clone();
        let vdom = VirtualDom::new(App)
            .with_root_context(platform)
            .with_root_context(WindowSize(options.size.0, options.size.1));
        let mut window = Headless::new(vdom, options.size, now_ms());
        let handles = slot.borrow().clone().ok_or("the window didn't build its screen")?;
        // Until the session has arrived and the window has drawn it: the
        // project in this copy, and a few frames for the canvases to size.
        let mut waited = 0;
        loop {
            advance(&hub, &mut window, &handles, step_ms);
            window.frame_cost(now_ms());
            waited += 1;
            if studio.borrow().project().items.all().len() > 1000 || waited > 2000 {
                break;
            }
        }
        for _ in 0..30 {
            advance(&hub, &mut window, &handles, step_ms);
            window.frame_cost(now_ms());
        }
        if result.opened_ms == 0.0 {
            result.opened_ms = opening.elapsed().as_secs_f64() * 1e3;
            let project = studio.borrow().project();
            (result.tracks, result.items) = (project.tracks.len(), project.items.all().len());
        }
        if let Some(out) = &options.probe {
            probe(&hub, &mut window, &handles, &studio, step_ms, out, &mut result.notes)?;
            break;
        }
        // Playing, as the owner had it: the playhead moving through it all.
        engine.transport.execute(TransportAction::Play).map_err(|why| why.to_string())?;
        let lanes = window.middle("[data-lanes]");
        let mixer = window.middle("[data-mixer]");
        let mut last_perf: Option<Perf> = None;
        let mut renderer = <anyrender_vello::VelloImageRenderer as anyrender::ImageRenderer>::new(options.size.0, options.size.1);
        let mut pixels = Vec::new();
        // A first frame on the GPU (its pipelines made), not counted.
        gpu_frame(&mut window, &mut renderer, &mut pixels, now_ms());
        // What a frame with nothing in it costs to render and read back: the
        // read back is the offscreen renderer's alone, taken off each frame.
        let empty: Vec<f64> = (0..20)
            .map(|_| {
                let started = Instant::now();
                anyrender::ImageRenderer::render_to_vec(&mut renderer, |_| {}, &mut pixels);
                started.elapsed().as_secs_f64() * 1e3
            })
            .collect();
        let readback = percentile(&mut empty.clone(), 0.5);
        result.readback_ms = readback;
        for _ in 0..options.rounds {
            for (step, frames) in script(lanes.is_some(), mixer.is_some()) {
                // What the canvas did in this phase alone.
                let _ = handles.arrangement.report();
                let mut pan_x = 0.0f32;
                for n in 0..frames {
                    let frame_span = tracing::info_span!("bench.frame", screenset = screenset.as_str(), step = step.name(), n);
                    let _frame = frame_span.enter();
                    let started = Instant::now();
                    advance(&hub, &mut window, &handles, step_ms);
                    let tick = started.elapsed();
                    let handled = Instant::now();
                    let input_span = tracing::info_span!("bench.input").entered();
                    match step {
                        Step::Pan(_, px, turn) => {
                            let (x, y) = lanes.unwrap_or_default();
                            if n == 0 {
                                window.middle_down((x, y), now_ms());
                            }
                            // Back and forth: `turn` frames one way, then the other.
                            let way = if (n / turn.max(1)) % 2 == 0 { -1.0 } else { 1.0 };
                            pan_x += way * px;
                            window.middle_move((x + pan_x, y), now_ms());
                            if n + 1 == frames {
                                window.middle_up((x + pan_x, y), now_ms());
                            }
                        }
                        Step::Lanes { lines, ctrl, alt, shift } | Step::Named(_, lines, ctrl, alt, shift) => {
                            let mut held = blitz_traits::events::Modifiers::empty();
                            held.set(blitz_traits::events::Modifiers::CONTROL, ctrl);
                            held.set(blitz_traits::events::Modifiers::ALT, alt);
                            held.set(blitz_traits::events::Modifiers::SHIFT, shift);
                            window.hold(held);
                            window.wheel(lanes.unwrap_or_default(), lines, now_ms());
                            window.hold(blitz_traits::events::Modifiers::empty());
                        }
                        Step::Mixer { lines } => window.wheel(mixer.unwrap_or_default(), lines, now_ms()),
                        Step::Idle => {}
                    }
                    drop(input_span);
                    let input = handled.elapsed();
                    let (work, resolve, encode, gpu) = gpu_frame(&mut window, &mut renderer, &mut pixels, now_ms());
                    let gpu = (gpu - readback).max(0.0);
                    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
                    let total = ms(started.elapsed()) - readback;
                    result.frames.push((
                        screenset.clone(),
                        step.name(),
                        Frame {
                            total,
                            tick: ms(tick),
                            input: ms(input),
                            work,
                            resolve,
                            encode,
                            gpu,
                        },
                    ));
                    let perf = window.in_runtime(|| handles.perf.peek().clone());
                    if perf.is_some() && perf != last_perf {
                        let report = perf.clone().unwrap_or_else(|| unreachable!());
                        // The window's own report took the canvas's counts
                        // for its second: they're this phase's too.
                        if let Some(arrangement) = report.arrangement {
                            result.phases.push((screenset.clone(), step.name(), arrangement));
                        }
                        result.reports.push((screenset.clone(), report));
                        last_perf = perf;
                    }
                }
                result.phases.push((screenset.clone(), step.name(), handles.arrangement.report()));
            }
        }
        engine.transport.execute(TransportAction::Stop).map_err(|why| why.to_string())?;
    }
    let _ = engine.run(Request {
        by: Author::LOCAL,
        action: ConnectionAction::Disconnect.into(),
    });
    Ok(result)
}

/// A razor drag over the lanes (Ctrl held, as a person makes one), a
/// picture mid-drag and after it, and a solo pressed as the panel presses
/// it, each step timed until its frame is drawn.
fn probe(
    hub: &Rc<RefCell<Hub>>,
    window: &mut Headless,
    handles: &crate::screen::Screen,
    studio: &Rc<RefCell<Studio>>,
    step_ms: f64,
    out: &Path,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    use blitz_traits::events::Modifiers;
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1e3;
    let (x, y) = window.middle("[data-lanes]").ok_or("no arrangement on screen")?;
    let mut frame = |window: &mut Headless, what: &str, notes: &mut Vec<String>| {
        let started = Instant::now();
        advance(hub, window, handles, step_ms);
        let cost = window.frame_cost(now_ms());
        notes.push(format!(
            "{what}: frame {:.1} ms (work {:.1}, scene {:.1})",
            ms(started.elapsed()),
            ms(cost.work),
            ms(cost.scene)
        ));
    };
    std::fs::create_dir_all(out).map_err(|why| why.to_string())?;
    let write = |window: &mut Headless, name: &str| -> Result<(), String> {
        let picture = window.pixels();
        let path = out.join(name);
        std::fs::write(&path, showcase_kit::film::png(&picture)).map_err(|why| format!("{}: {why}", path.display()))
    };
    window.hold(Modifiers::CONTROL);
    let started = Instant::now();
    window.down((x, y), now_ms());
    notes.push(format!("razor press: {:.1} ms", ms(started.elapsed())));
    for n in 1..=6 {
        let started = Instant::now();
        window.move_to((x + 60.0 * n as f32, y + 25.0 * n as f32), true, now_ms());
        notes.push(format!("razor move {n}: {:.1} ms", ms(started.elapsed())));
        frame(window, "  then", notes);
    }
    write(window, "razor-mid-drag.png")?;
    let started = Instant::now();
    window.up((x + 360.0, y + 150.0), now_ms());
    notes.push(format!("razor release: {:.1} ms", ms(started.elapsed())));
    window.hold(Modifiers::empty());
    frame(window, "  then", notes);
    frame(window, "  then", notes);
    notes.push(format!("razor areas held: {}", studio.borrow().timeline().presence.razor.len()));
    write(window, "razor-after.png")?;
    // A pan, the middle button held and dragged 600 px left.
    let before = studio.borrow().timeline().view.scroll;
    window.middle_down((x, y), now_ms());
    for n in 1..=6 {
        window.middle_move((x - 100.0 * n as f32, y), now_ms());
        frame(window, "  pan", notes);
    }
    window.middle_up((x - 600.0, y), now_ms());
    for _ in 0..30 {
        frame(window, "  after", notes);
    }
    notes.push(format!(
        "pan: the view scrolled from {before:.2} s to {:.2} s",
        studio.borrow().timeline().view.scroll
    ));
    // A solo, as the track panel's button sends it.
    let track = studio
        .borrow()
        .project()
        .tracks
        .all()
        .first()
        .map(|track| track.id)
        .ok_or("no tracks")?;
    let soloed = studio.borrow().project().mixer.strip(track).soloed;
    let edit: timeline_view_model::Edit = mixer_view_model::Edit::from(mixer::MixerAction::SetSolo {
        id: track,
        soloed: !soloed,
    })
    .into();
    let _ = handles.arrangement.report();
    let started = Instant::now();
    window.in_runtime(|| handles.run(edit));
    notes.push(format!("solo run: {:.1} ms", ms(started.elapsed())));
    for n in 1..=4 {
        frame(window, &format!("  solo frame {n}"), notes);
    }
    let report = handles.arrangement.report();
    notes.push(format!(
        "soloed now: {}; the arrangement meanwhile: {} renders, longest {:.1} ms, lanes built {}, publish longest {:.1} ms",
        studio.borrow().project().mixer.strip(track).soloed,
        report.renders,
        report.render_max_ms,
        report.lanes_built,
        report.publish_max_ms
    ));
    Ok(())
}

/// The clock a display frame on, the engine's frames taken in, the screen ticked.
fn advance(hub: &Rc<RefCell<Hub>>, window: &mut Headless, handles: &crate::screen::Screen, step_ms: f64) {
    let now = now_ms() + step_ms;
    NOW_MS.with(|clock| clock.set(now));
    let _ = hub;
    let handles = handles.clone();
    window.in_runtime(|| handles.tick());
}

/// Percentile `p` (0..1) of `values`, sorted in place.
fn percentile(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let at = ((values.len() as f64 - 1.0) * p).round() as usize;
    values[at.min(values.len() - 1)]
}

/// Mean, p99 and worst of `values`.
fn spread(mut values: Vec<f64>) -> (f64, f64, f64) {
    let mean = if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    };
    let p99 = percentile(&mut values, 0.99);
    (mean, p99, values.last().copied().unwrap_or(0.0))
}

impl Run {
    /// The table: frame times by screenset and step, and the window's own
    /// report's keys over the run (mean and worst second).
    #[must_use]
    pub fn table(&self, hz: f64) -> String {
        use std::fmt::Write as _;
        let budget = 1000.0 / hz;
        let mut out = String::new();
        for note in &self.notes {
            let _ = writeln!(out, "{note}");
        }
        let _ = writeln!(
            out,
            "golden session: {} tracks, {} items, opened and first drawn in {:.0} ms",
            self.tracks, self.items, self.opened_ms
        );
        let _ = writeln!(
            out,
            "frame budget at {hz:.0} Hz: {budget:.2} ms (a long frame is over it); the offscreen read back, {:.2} ms a frame, taken off",
            self.readback_ms
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| screenset | step | frames | mean ms | p99 ms | worst ms | long | tick | input | work | resolve | encode | encode p99 | gpu |"
        );
        let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        let mut keys: Vec<(String, &'static str)> = Vec::new();
        for (set, step, _) in &self.frames {
            if !keys.iter().any(|(s, n)| s == set && n == step) {
                keys.push((set.clone(), step));
            }
        }
        let row = |out: &mut String, set: &str, step: &str, frames: Vec<&Frame>| {
            let (mean, p99, worst) = spread(frames.iter().map(|f| f.total).collect());
            let long = frames.iter().filter(|f| f.total > budget).count();
            let avg = |f: fn(&Frame) -> f64| frames.iter().map(|x| f(x)).sum::<f64>() / frames.len().max(1) as f64;
            let (_, encode_p99, _) = spread(frames.iter().map(|f| f.encode).collect());
            let _ = writeln!(
                out,
                "| {set} | {step} | {} | {mean:.2} | {p99:.2} | {worst:.2} | {long} | {:.2} | {:.2} | {:.2} | {:.2} | {:.2} | {encode_p99:.2} | {:.2} |",
                frames.len(),
                avg(|f| f.tick),
                avg(|f| f.input),
                avg(|f| f.work),
                avg(|f| f.resolve),
                avg(|f| f.encode),
                avg(|f| f.gpu)
            );
        };
        for (set, step) in &keys {
            let frames: Vec<&Frame> = self
                .frames
                .iter()
                .filter(|(s, n, _)| s == set && n == step)
                .map(|(_, _, f)| f)
                .collect();
            row(&mut out, set, step, frames);
        }
        row(&mut out, "all", "all", self.frames.iter().map(|(_, _, f)| f).collect());
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "What the arrangement drew in each phase (incomplete: frames that left items undrawn for a later frame):"
        );
        let _ = writeln!(out);
        let _ = writeln!(
            out,
            "| screenset | step | lanes frames | incomplete | most undrawn | fitted | recorded | paint ms | paint worst ms | renders | render worst ms |"
        );
        let _ = writeln!(out, "|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|");
        let mut seen: Vec<(String, &'static str)> = Vec::new();
        for (set, step, _) in &self.phases {
            if seen.iter().any(|(s, n)| s == set && n == step) {
                continue;
            }
            seen.push((set.clone(), step));
            let all: Vec<_> = self
                .phases
                .iter()
                .filter(|(s, n, _)| s == set && n == step)
                .map(|(_, _, r)| r)
                .collect();
            let sum = |f: fn(&timeline_view::ArrangementReport) -> f64| all.iter().map(|r| f(r)).sum::<f64>();
            let max = |f: fn(&timeline_view::ArrangementReport) -> f64| all.iter().map(|r| f(r)).fold(0.0, f64::max);
            let _ = writeln!(
                out,
                "| {set} | {step} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} | {:.2} | {:.2} | {:.0} | {:.2} |",
                sum(|r| f64::from(r.canvas.painted)),
                sum(|r| f64::from(r.canvas.incomplete)),
                max(|r| r.canvas.undrawn_max as f64),
                sum(|r| r.canvas.fitted as f64),
                sum(|r| r.canvas.recorded as f64),
                max(|r| r.canvas.paint_ms),
                max(|r| r.canvas.paint_max_ms),
                sum(|r| f64::from(r.renders)),
                max(|r| r.render_max_ms)
            );
        }
        let _ = writeln!(out);
        let _ = writeln!(out, "The window's screen report, per second (mean / worst second):");
        let _ = writeln!(out);
        let _ = writeln!(out, "| key | mean | worst |");
        let _ = writeln!(out, "|---|---:|---:|");
        let key = |out: &mut String, name: &str, values: Vec<f64>| {
            let mean = values.iter().sum::<f64>() / values.len().max(1) as f64;
            let worst = values.iter().copied().fold(0.0, f64::max);
            let _ = writeln!(out, "| {name} | {mean:.1} | {worst:.1} |");
        };
        let arr: Vec<_> = self.reports.iter().filter_map(|(_, p)| p.arrangement).collect();
        let mix: Vec<_> = self.reports.iter().filter_map(|(_, p)| p.mixer).collect();
        key(&mut out, "ui_arrangement_render_ms", arr.iter().map(|a| a.render_ms).collect());
        key(
            &mut out,
            "ui_arrangement_render_max_ms",
            arr.iter().map(|a| a.render_max_ms).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_renders",
            arr.iter().map(|a| f64::from(a.renders)).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_publish_max_ms",
            arr.iter().map(|a| a.publish_max_ms).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_lanes_built",
            arr.iter().map(|a| f64::from(a.lanes_built)).collect(),
        );
        key(&mut out, "ui_arrangement_paint_ms", arr.iter().map(|a| a.canvas.paint_ms).collect());
        key(
            &mut out,
            "ui_arrangement_paint_max_ms",
            arr.iter().map(|a| a.canvas.paint_max_ms).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_pages_recorded",
            arr.iter().map(|a| a.canvas.recorded as f64).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_pages_stretched",
            arr.iter().map(|a| a.canvas.pending as f64).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_placed_max",
            arr.iter().map(|a| a.canvas.placed_max as f64).collect(),
        );
        key(
            &mut out,
            "ui_arrangement_wave_columns",
            arr.iter().map(|a| a.canvas.columns as f64).collect(),
        );
        key(&mut out, "ui_mixer_paint_ms", mix.iter().map(|m| m.paint_ms).collect());
        key(&mut out, "ui_mixer_paint_max_ms", mix.iter().map(|m| m.paint_max_ms).collect());
        key(&mut out, "ui_mixer_reused", mix.iter().map(|m| f64::from(m.reused)).collect());
        key(&mut out, "ui_mixer_pages_recorded", mix.iter().map(|m| m.recorded as f64).collect());
        out
    }
}
