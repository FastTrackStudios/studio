//! The running app reached from outside (`agent-socket`): what an agent's
//! tools (`studio mcp`, `studio do`, `studio look`) act through, on the
//! session and the windows the owner is looking at.
//!
//! A request from the control socket waits in an [`Inbox`] until the window
//! it's for takes it in, on its next frame ([`Slot::serve`], called from
//! `Screen::tick`). The window runs it as a press would: as the window's own
//! person, so it shows at once, is sent to everyone, and is undone by that
//! person's undo. What no window serves (a render, a listen, the set's
//! songs) goes to the engine, on the socket's thread, never the audio
//! thread.
//!
//! **A look** ([`Host::look`]) is what a window shows, whatever the desktop
//! does with it (covered, minimised, on another workspace or monitor, the
//! screen locked): Studio's own drawing, never a screen capture.
//! - A window on screen (the main one or a pop-out): its **presented
//!   frame**, read back from its GPU by app-shell's shot (`shot <path.png>
//!   window <id>`): what the person sees, GPU widgets (the arrangement
//!   canvas, the mixer's) included, open menus and popups, hover, scroll and
//!   all. `source` says so ("presented frame"); where app-shell can't read
//!   the frame back (no GPU, a hidden window) it paints the window's
//!   document again on the CPU and says that instead ("repainted without
//!   GPU widgets", with `why`).
//! - A headless window: the window **drawn again from the same state** (its
//!   person's Studio, its screenset, view, selection, playhead) at its size.
//! - Either way, the anchor tree (each element and anchor on screen: its
//!   attributes, text and box) comes from the same-state drawing, laid out
//!   at the window's size, so a crop to an anchor lands where it is.
//!
//! Not in a repainted or drawn picture: anything a panel draws only into a
//! GPU texture of its own (the effect views' glow shaders, the arrangement
//! canvas's GPU items) and a video frame. Never in a picture: the stage
//! viewer, a program of its own (`visualizer-3d`: it would need a control
//! socket of its own that renders its scene offscreen to a PNG on request).

use std::{
    cell::RefCell,
    collections::VecDeque,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

use actions::{ActionError, Refusal, Request};
use agent_socket::{Agent, Framing, Look, Passes, PointStep, Pointing};
use base64::Engine as _;
use dioxus::prelude::ReadableExt as _;
use serde_json::{Value, json};
use studio_engine::Engine;

use crate::screen::{Platform, Screen};

/// What a request asks a window for.
#[expect(
    clippy::large_enum_variant,
    reason = "a request is built once and sent; boxing a variant would change every caller"
)]
enum Ask {
    HistoryReady(bool),
    Run(Request),
    Freeze(Box<project::ProjectState>, item::ItemAction),
    InsertSong,
    Inserts(Box<project::ProjectState>, Vec<actions::Action>),
    /// The effect chains as its copy of the project has them.
    Chains,
    Describe,
    /// The window drawn again from its state at `size` points: its
    /// elements, and its pixels when `picture`.
    Draw {
        size: (u32, u32),
        density: f32,
        picture: bool,
        anchor: Option<String>,
        press: Vec<String>,
        framing: Framing,
        at: Option<[f64; 2]>,
    },
    /// The views and the themes a look can ask for.
    Views,
    /// An agent's action, done: where it's at work, for everyone to see.
    Did(actions::Action),
    /// One input to the arrangement's pointer, as the mouse's.
    Point(timeline_view::PointerInput),
    /// What runs a computed edit on this window's copy, on our thread: the
    /// engine for it, what its person must be allowed, and whether it edits
    /// (undo waits for it then).
    Apart(Arc<Engine>, Option<session::Permission>, bool),
    /// A step made that way on a song since a version, and what it's known
    /// by: to be sent to everyone.
    Stepped(u64, sync::Version, Option<String>, Option<Arc<()>>),
    /// How many edits it's still working out, and what it last refused.
    Working,
}

enum Answer {
    HistoryReady(u64, Result<bool, &'static str>),
    Saving(mpsc::Receiver<Result<Option<Value>, Refusal>>),
    /// The song at this path is on its way: whether it opened.
    Opening(String, mpsc::Receiver<Result<(), String>>),
    Ran(Result<Option<Value>, Refusal>),
    InsertSong(Box<project::ProjectState>),
    Changed,
    Chains(effect_chains::EffectChains),
    Described(Value),
    Drawn(Result<Drawn, String>),
    Pointed(Result<Value, String>),
    /// With what's held while an edit is worked out.
    Apart(Result<crate::studio::Apart, Refusal>, Option<Arc<()>>),
    Stepped,
    Working(usize, Option<String>),
}

/// A window drawn again from its state.
pub(crate) struct Drawn {
    pub(crate) elements: Vec<Value>,
    /// The box of the element the anchor asked for, in points.
    anchor: Option<[f64; 4]>,
    picture: Option<Picture>,
    pub(crate) screenset: Option<String>,
    took: Duration,
    /// Each press asked for: what it matched and how long it took.
    pressed: Vec<Value>,
    /// What's at the point asked about.
    pub(crate) under: Option<Value>,
}

/// RGBA pixels.
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

struct Job {
    edit: Option<crate::meter::EditTime>,
    ticket: Option<Arc<()>>,
    window: usize,
    /// The agent asking, where it says who it is.
    who: Option<Agent>,
    ask: Ask,
    reply: mpsc::Sender<(Answer, Option<sync::Version>)>,
}

/// The requests waiting for the windows to take them in.
#[derive(Clone, Default)]
pub struct Inbox(Arc<Waiting>);

#[derive(Default)]
struct Waiting {
    queue: Mutex<Queue>,
    kept: std::sync::Condvar,
    /// The agents let in, and those stopped: the app's, for every window.
    passes: Arc<Passes>,
}

#[derive(Default)]
struct Queue {
    jobs: VecDeque<Job>,
    windows: std::collections::BTreeMap<usize, std::task::Waker>,
}

impl Inbox {
    /// The passes made for agents ([`agent_socket::Passes`]).
    pub(crate) fn passes(&self) -> &Arc<Passes> {
        &self.0.passes
    }

    #[cfg(test)]
    fn put(
        &self,
        window: usize,
        ask: Ask,
        ticket: Option<Arc<()>>,
        edit: Option<crate::meter::EditTime>,
    ) -> mpsc::Receiver<(Answer, Option<sync::Version>)> {
        self.put_by(None, window, ask, ticket, edit)
    }

    fn put_by(
        &self,
        who: Option<Agent>,
        window: usize,
        ask: Ask,
        ticket: Option<Arc<()>>,
        edit: Option<crate::meter::EditTime>,
    ) -> mpsc::Receiver<(Answer, Option<sync::Version>)> {
        let (reply, answer) = mpsc::channel();
        let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        queue.jobs.push_back(Job {
            edit,
            window,
            who,
            ask,
            reply,
            ticket,
        });
        let wake = queue.windows.remove(&window);
        drop(queue);
        self.0.kept.notify_one();
        if let Some(wake) = wake {
            wake.wake();
        }
        answer
    }

    /// A kept process serves all its windows on one thread. Sleep only
    /// while their shared queue is empty, at most to the next frame.
    pub(crate) fn wait(&self, time: Duration) {
        let queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
        drop(
            self.0
                .kept
                .wait_timeout_while(queue, time, |queue| queue.jobs.is_empty())
                .unwrap_or_else(PoisonError::into_inner),
        );
    }

    /// Register under the same lock as insertion so an arrival between
    /// serving one batch and waiting for the next cannot get lost.
    pub(crate) async fn ready(&self, window: usize) {
        std::future::poll_fn(|cx| {
            let mut queue = self.0.queue.lock().unwrap_or_else(PoisonError::into_inner);
            if queue.jobs.iter().any(|job| job.window == window) {
                return std::task::Poll::Ready(());
            }
            queue.windows.insert(window, cx.waker().clone());
            std::task::Poll::Pending
        })
        .await
    }

    /// Only a request the window hasn't taken can still be cancelled: one it
    /// has is being done.
    fn cancel(&self, ticket: &Arc<()>) -> bool {
        let jobs = &mut self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).jobs;
        let Some(index) = jobs
            .iter()
            .position(|job| job.ticket.as_ref().is_some_and(|t| Arc::ptr_eq(t, ticket)))
        else {
            return false;
        };
        jobs.remove(index);
        true
    }

    fn take(&self, window: usize) -> Vec<Job> {
        let waiting = &mut self.0.queue.lock().unwrap_or_else(PoisonError::into_inner).jobs;
        let (mine, others): (VecDeque<Job>, VecDeque<Job>) = waiting.drain(..).partition(|job| job.window == window);
        *waiting = others;
        mine.into()
    }
}

/// One window's place in the inbox, on its [`Platform`].
#[derive(Clone)]
pub struct Slot {
    pub inbox: Inbox,
    pub window: usize,
}

impl Slot {
    /// Take in and answer this window's requests: from its frame loop. How
    /// many there were.
    pub fn serve(&self, screen: &Screen, platform: &Platform) -> usize {
        let jobs = self.inbox.take(self.window);
        let served = jobs.len();
        for job in jobs {
            let before = platform.studio.borrow().published_version();
            let named = job.who.as_ref().map(|agent| agent.name.clone());
            platform.studio.borrow_mut().agent = named.clone();
            let answer = match job.ask {
                Ask::Run(request) if let Some(why) = takes_anothers(&request.action, named.as_deref(), platform) => Answer::Ran(Err(why)),
                Ask::Run(request) if let Some(why) = opens_first(&request.action, platform) => Answer::Ran(Err(why)),
                Ask::Apart(_, _, true) if let Some(why) = replaces_the_song(platform) => Answer::Apart(Err(why), None),
                Ask::HistoryReady(disk) => Answer::HistoryReady(platform.studio.borrow().song(), screen.history_wait(disk)),
                Ask::InsertSong => Answer::InsertSong(Box::new(platform.studio.borrow().state())),
                Ask::Inserts(before, actions) => {
                    if platform.studio.borrow().state() != *before {
                        Answer::Changed
                    } else {
                        let by = platform.studio.borrow().who().author;
                        let result = platform.studio.borrow_mut().execute_all(by, actions, (platform.now_ms)());
                        screen.redraw();
                        Answer::Ran(result.map(|_| None))
                    }
                }
                Ask::Run(request)
                    if matches!(
                        request.action,
                        actions::Action::ProjectFile(project_file::ProjectFileAction::SaveSession { .. })
                    ) =>
                {
                    let (reply, saved) = mpsc::channel();
                    match screen.from(crate::studio::Source::Socket, || screen.socket_save(request.action, reply)) {
                        Ok(()) => Answer::Saving(saved),
                        Err(why) => Answer::Ran(Err(why)),
                    }
                }
                Ask::Run(request) if matches!(request.action, actions::Action::History(_)) => {
                    screen.from(crate::studio::Source::Socket, || {
                        if let Some(apart) = screen.socket_history(&request.action) {
                            Answer::Apart(Ok(apart), Some(screen.agent_at_work()))
                        } else {
                            Answer::Ran(screen.timed_request(request.action, job.edit))
                        }
                    })
                }
                Ask::Run(request) => screen.from(crate::studio::Source::Socket, || match opens(&request.action, platform) {
                    Some(path) => match screen.socket_open(path) {
                        Ok(opened) => Answer::Opening(path.to_owned(), opened),
                        Err(why) => Answer::Ran(Err(Refusal::ProjectFile(why))),
                    },
                    None => {
                        let another = is_another_song(&request.action);
                        let ran = screen.timed_request(request.action, job.edit);
                        if let (true, Ok(_), Some(places), Some(hub)) = (another, &ran, &platform.home, &platform.hub) {
                            places.holds_the_open_song(&hub.borrow());
                        }
                        Answer::Ran(ran)
                    }
                }),
                Ask::Freeze(before, edit) => {
                    // Check and commit on the same window turn. The song could
                    // have changed while the offline mix rendered.
                    if platform.studio.borrow().state() != *before {
                        Answer::Changed
                    } else {
                        Answer::Ran(screen.from(crate::studio::Source::Socket, || screen.run_request(edit.into())))
                    }
                }
                Ask::Chains => Answer::Chains(platform.studio.borrow().state().effects),
                Ask::Describe => Answer::Described(describe(self.window, screen)),
                Ask::Draw {
                    size,
                    density,
                    picture,
                    anchor,
                    press,
                    framing,
                    at,
                } => Answer::Drawn(draw(
                    platform,
                    screen,
                    Drawing { size, density },
                    Shows {
                        picture,
                        anchor: anchor.as_deref(),
                        press: &press,
                        framing: &framing,
                        at,
                    },
                )),
                Ask::Views => Answer::Described(crate::framed::views(
                    platform.studio.borrow().workspace(),
                    platform.themes.as_deref(),
                )),
                Ask::Apart(engine, needed, edits) => {
                    let at_work = edits.then(|| screen.agent_at_work());
                    if edits {
                        let source = crate::studio::Source::Socket;
                        screen.from(source, || platform.studio.borrow_mut().keep_apart(|| true));
                    }
                    let studio = platform.studio.borrow();
                    Answer::Apart(studio.may(needed).map(|()| studio.apart_on(engine)), at_work)
                }
                Ask::Stepped(song, before, called, _at_work) => {
                    // The control socket's edit, as one it runs here is.
                    screen.from(crate::studio::Source::Socket, || {
                        platform
                            .studio
                            .borrow_mut()
                            .stepped_apart(song, before, crate::steps::Way::New, called)
                    });
                    screen.redraw_after_edit(job.edit);
                    Answer::Stepped
                }
                Ask::Did(action) => {
                    if let Some(agent) = named.as_deref() {
                        screen.agent_did(agent, &action);
                    }
                    Answer::Changed
                }
                Ask::Working => {
                    let (working, refused) = screen.still_working();
                    Answer::Working(working, refused)
                }
                Ask::Point(input) => Answer::Pointed(screen.from(crate::studio::Source::AgentPointer, || point_in(screen, input))),
            };
            if matches!(answer, Answer::Ran(Err(Refusal::Mixer(mixer::MixerError::Locked)))) {
                use dioxus::prelude::WritableExt as _;
                let mut refusal = screen.refused;
                refusal.set(Some(mixer::MixerError::Locked.to_string()));
            }
            platform.studio.borrow_mut().agent = None;
            // An apart edit was made before this turn but published here.
            let after = platform.studio.borrow().published_version();
            let published = (before != after || matches!(answer, Answer::Stepped)).then_some(after).flatten();
            let _ = job.reply.send((answer, published));
        }
        served
    }
}

/// Why the agent called `agent` may not go through the undo by `action`: the
/// step it would take back, or bring again, is somebody else's. A person's
/// command line (no name) goes through it as its keys do.
fn takes_anothers(action: &actions::Action, agent: Option<&str>, platform: &Platform) -> Option<Refusal> {
    let agent = agent?;
    let way = crate::steps::Way::of(action);
    let whose = platform.studio.borrow().step_ahead(&way)?;
    let why = match whose {
        Some(name) if *name == *agent => return None,
        Some(name) => format!("the step is {name}'s, not {agent}'s"),
        None => format!("the step is a person's, not {agent}'s"),
    };
    Some(Refusal::Action(ActionError::NotForThisAgent {
        name: action.name().to_string(),
        why: format!("{why}: take back one of your own wherever it is with revert.revert_step"),
    }))
}

/// Whether `action` puts a song the engine makes in place of the one open.
fn is_another_song(action: &actions::Action) -> bool {
    use project_file::ProjectFileAction as File;
    matches!(
        action,
        actions::Action::ProjectFile(
            File::NewSession(_) | File::OpenAsItsOwnSong { .. } | File::ImportOldSession { .. } | File::ImportShow { .. }
        )
    )
}

/// Why `action` can't be done while a song is opening: an edit would be made
/// on the song on its way out, and be gone with it; another song would take
/// the place of the one coming, the folder held being that one's.
fn opens_first(action: &actions::Action, platform: &Platform) -> Option<Refusal> {
    let edits = action.is_document_edit() || matches!(action, actions::Action::History(_) | actions::Action::Revert(_));
    if edits {
        return replaces_the_song(platform);
    }
    let hub = platform.hub.as_ref().filter(|_| is_another_song(action))?.borrow();
    hub.opening_in_window().then(|| still_opening(hub.opening_name()))
}

/// The refusal of an edit while the song open is about to be another.
fn replaces_the_song(platform: &Platform) -> Option<Refusal> {
    let hub = platform.hub.as_ref()?.borrow();
    hub.engine_is_opening().then(|| still_opening(hub.opening_name()))
}

fn still_opening(name: &str) -> Refusal {
    let why = format!("{name} is still opening: ask again once it's open");
    Refusal::ProjectFile(project_file::ProjectFileError::NotYet { why })
}

/// The song `action` opens in place of the one open, where the window has
/// Home to open it from.
fn opens<'a>(action: &'a actions::Action, platform: &Platform) -> Option<&'a str> {
    use project_file::ProjectFileAction::OpenSession;
    let actions::Action::ProjectFile(OpenSession {
        name: None,
        path: Some(path),
    }) = action
    else {
        return None;
    };
    (!path.is_empty() && platform.home.is_some() && platform.hub.is_some()).then_some(path)
}

/// What a window is and shows, for `windows`.
fn describe(window: usize, screen: &Screen) -> Value {
    let studio = screen.studio().borrow();
    let timeline = studio.timeline();
    json!({
        "window": window,
        "id": window_id(window),
        "title": format!("{} — {}", crate::launch::product().name(), studio.who().name),
        "name": studio.who().name,
        "author": studio.who().author,
        "screenset": screen.screenset(),
        "selected_tracks": timeline.presence.tracks,
        "selected_items": timeline.presence.items,
        "edit_cursor": timeline.presence.edit_cursor,
        "time_selection": timeline.presence.time_selection,
        "refused": screen.refused.peek().clone(),
        "status":crate::status::describe(screen),
    })
}

/// Window `window`'s id: app-shell's `main`, or the pop-out `person-<n>`
/// (`native.rs`).
fn window_id(window: usize) -> String {
    if window == 0 {
        "main".to_owned()
    } else {
        format!("person-{window}")
    }
}

/// How long a window may take to answer before it's said not to.
const WINDOW_ANSWERS_WITHIN: Duration = Duration::from_secs(60);

/// How long an edit may take to work out before its caller is told it goes
/// on (a whole kit's hits found in a long song: under a minute).
const WORKED_OUT_WITHIN: Duration = Duration::from_secs(600);

/// How long an edit's answer waits for the edit to be on the disk before it
/// says that it isn't yet ([`NOT_ON_DISK`]).
const ON_DISK_WITHIN: Duration = Duration::from_secs(2);

/// Beside an edit's answer when the edit is made and not on the disk yet:
/// why not. `project_file.save_session` waits until everything is.
pub(crate) const NOT_ON_DISK: &str = "not_on_disk";

/// `answer`, its edit made and not on the disk yet: no refusal, the edit is
/// there. A refusal of its own stays one.
fn made_not_on_disk(answer: Answer, why: &str) -> Answer {
    let said = json!({ NOT_ON_DISK: format!("made, not yet on the disk: {why}") });
    match answer {
        Answer::Ran(Ok(answer)) => Answer::Ran(Ok(Some(beside(answer, &said)))),
        Answer::Pointed(Ok(answer)) => Answer::Pointed(Ok(beside(Some(answer), &said))),
        Answer::Stepped => Answer::Ran(Ok(Some(said))),
        other => other,
    }
}

/// `answer` with what `said` says beside its fields, or beside `result`
/// when it isn't an object.
fn beside(answer: Option<Value>, said: &Value) -> Value {
    let mut fields = match answer {
        None | Some(Value::Null) => serde_json::Map::new(),
        Some(Value::Object(fields)) => fields,
        Some(result) => serde_json::Map::from_iter([("result".to_owned(), result)]),
    };
    if let Some(why) = said.get(NOT_ON_DISK) {
        fields.insert(NOT_ON_DISK.to_owned(), why.clone());
    }
    Value::Object(fields)
}

/// How often a window is asked whether it's done.
const LOOKED_AT_EVERY: Duration = Duration::from_millis(30);

/// The size a window with no size of its own is drawn at (a headless one).
const HEADLESS_SIZE: (u32, u32) = (1440, 900);

/// The app as the control socket's host: its windows (`windows` of them,
/// each on the inbox) and its engine.
#[derive(Clone)]
pub struct Host {
    pub inbox: Inbox,
    pub windows: usize,
    pub engine: Arc<Engine>,
    /// The windows' shot socket (app-shell's, `shot <path.png> window
    /// <id>`), when a window is on screen.
    pub shots: Option<PathBuf>,
    /// Whose calls these are ([`agent_socket::Host::acting`]).
    pub who: Option<Agent>,
}

impl Host {
    fn ask(&self, window: usize, ask: Ask) -> Option<Answer> {
        self.ask_timed(window, ask, None)
    }

    fn ask_timed(&self, window: usize, ask: Ask, edit: Option<crate::meter::EditTime>) -> Option<Answer> {
        self.ask_within(WINDOW_ANSWERS_WITHIN, window, ask, edit)
    }

    fn ask_within(&self, within: Duration, window: usize, ask: Ask, edit: Option<crate::meter::EditTime>) -> Option<Answer> {
        // Said not to have happened, it must never happen after all: a save
        // would overwrite a retry, an edit be made twice.
        let ticket = matches!(ask, Ask::Run(_) | Ask::Inserts(..) | Ask::Freeze(..)).then(|| Arc::new(()));
        // Made already, on its way to everybody.
        let made = matches!(ask, Ask::Stepped(..));
        let waiting = self.inbox.put_by(self.who.clone(), window, ask, ticket.clone(), edit);
        let (answer, published) = match waiting.recv_timeout(within) {
            Ok(reply) => reply,
            Err(mpsc::RecvTimeoutError::Timeout) if made || ticket.as_ref().is_some_and(|t| !self.inbox.cancel(t)) => {
                waiting.recv().ok()?
            }
            Err(_) => return None,
        };
        if let Answer::Saving(saved) = answer {
            return Some(Answer::Ran(saved.recv().unwrap_or_else(|_| {
                Err(Refusal::ProjectFile(project_file::ProjectFileError::NotYet {
                    why: "Save worker closed before confirmation".into(),
                }))
            })));
        }
        if let Answer::Opening(path, opened) = answer {
            let opened = opened.recv().unwrap_or_else(|_| Err("the window closed before it was open".into()));
            return Some(Answer::Ran(match opened {
                Ok(()) => Ok(serde_json::to_value(project_file::FileDone::Done).ok()),
                Err(why) => Err(Refusal::ProjectFile(project_file::ProjectFileError::Disk { path, why })),
            }));
        }
        // A worker handoff has no result yet. Keep timing through Stepped.
        let edit = edit.filter(|_| !matches!(answer, Answer::Apart(..)));
        // The window has sent the edit. Only the socket thread waits for
        // the engine to take it in and the writer to put it on disk.
        if let Some(edit) = edit {
            edit.mark("window reply");
        }
        let answer = match published.map(|version| self.on_disk(&version)) {
            Some(Err(why)) => made_not_on_disk(answer, &why),
            _ => answer,
        };
        if let Some(edit) = edit {
            edit.mark("socket reply");
        }
        Some(answer)
    }

    /// Wait for the history file to have the edit at `version`; behind
    /// already, not at all: a script's next edits aren't each held up by a
    /// disk that doesn't answer.
    fn on_disk(&self, version: &sync::Version) -> Result<(), String> {
        let behind = self.engine.saving_for().is_some_and(|since| since >= ON_DISK_WITHIN);
        let within = if behind { Duration::ZERO } else { ON_DISK_WITHIN };
        self.engine.wait_for_history(version, within)
    }

    fn draw(&self, window: usize, drawing: Drawing, picture: bool, look: &Look) -> Result<Drawn, String> {
        let Drawing { size, density } = drawing;
        match self.ask(
            window,
            Ask::Draw {
                size,
                density,
                picture,
                anchor: look.anchor.clone(),
                press: look.press.clone(),
                framing: look.framing.clone(),
                at: look.at,
            },
        ) {
            Some(Answer::Drawn(drawn)) => drawn,
            _ => Err(format!("window {window} didn't answer within {WINDOW_ANSWERS_WITHIN:?}")),
        }
    }

    /// One input given to `window`'s arrangement pointer, on its next frame.
    fn feed(&self, window: usize, input: timeline_view::PointerInput) -> Result<Value, String> {
        match self.ask(window, Ask::Point(input)) {
            Some(Answer::Pointed(pointed)) => pointed,
            _ => Err(format!("window {window} didn't answer within {WINDOW_ANSWERS_WITHIN:?}")),
        }
    }

    /// One step of a pointing, timed; a move made over its time, a move a
    /// frame or as many as asked, so the owner sees it go.
    fn point_step(&self, window: usize, step: PointStep, held: ::tool::Held) -> Result<Value, String> {
        use timeline_view::PointerInput;
        use timeline_view_model::pointing::{Target, path};
        let target = |words: &str| {
            crate::window_pointer::element_target(words).map_or_else(|| Target::parse(words).map_err(|why| why.to_string()), Ok)
        };
        let began = Instant::now();
        let mut done = match step {
            PointStep::Press { at, button, clicks } => {
                let button = button_named(button.as_deref())?;
                let mut done = self.feed(
                    window,
                    PointerInput::Press {
                        at: target(&at)?,
                        held,
                        button,
                        clicks,
                    },
                )?;
                done["do"] = json!(if clicks >= 2 { "double-click" } else { "press" });
                done
            }
            PointStep::Move { to, steps, ms: over } => {
                let placed = self.feed(window, PointerInput::Place { at: target(&to)? })?;
                let end = point_of(&placed["at"]).ok_or("the window said nowhere")?;
                // From where the pointer is (nowhere yet: straight there).
                let points = match point_of(&placed["from"]) {
                    Some(from) => path(from, end, PointStep::moves(steps, over)),
                    None => vec![end],
                };
                let count = u64::try_from(points.len()).unwrap_or(1).max(1);
                let (mut committed, mut slowest, mut last) = (Vec::new(), Duration::ZERO, Value::Null);
                for (n, (x, y)) in (1..).zip(points) {
                    let due = began + Duration::from_millis(over * n / count);
                    if let Some(wait) = due.checked_duration_since(Instant::now()) {
                        std::thread::sleep(wait);
                    }
                    let asked = Instant::now();
                    last = self.feed(
                        window,
                        PointerInput::Move {
                            to: Target::Window { x, y },
                            held,
                        },
                    )?;
                    slowest = slowest.max(asked.elapsed());
                    committed.extend(last["committed"].as_array().cloned().unwrap_or_default());
                }
                last["do"] = json!("move");
                last["from"] = placed["from"].clone();
                last["moves"] = json!(count);
                last["committed"] = Value::Array(committed);
                last["slowest_move_ms"] = json!(ms(slowest));
                last
            }
            PointStep::Release { at } => {
                let at = at.as_deref().map(target).transpose()?;
                let mut done = self.feed(window, PointerInput::Release { at, held })?;
                done["do"] = json!("release");
                done
            }
            PointStep::Wheel { at, lines, across } => {
                let at = at.as_deref().map(target).transpose()?;
                let mut done = self.feed(window, PointerInput::Wheel { at, lines, across, held })?;
                done["do"] = json!("wheel");
                done
            }
            PointStep::Wait { ms: wait } => {
                std::thread::sleep(Duration::from_millis(wait));
                json!({ "do": "wait" })
            }
        };
        done["took_ms"] = json!(ms(began.elapsed()));
        Ok(done)
    }
}

/// An agent's pointer input given to what it's aimed at: the window's own
/// document for an element named by selector (`[data-mode]`) or a drag
/// begun there; the mixer's (`mixer.fader[track=Bass]`, a strip's anchor,
/// a window point over its strips, or a drag begun there); the MIDI
/// editor's (`midi.note[pitch=60]`, a note's anchor, a point over it, or a
/// drag begun there); the window's own document again for any other window
/// point off the arrangement's lanes (the title bar, the dock, a bay); else
/// the arrangement's.
pub(crate) fn point_in(screen: &Screen, input: timeline_view::PointerInput) -> Result<Value, String> {
    use crate::screen::PointerOn;
    use crate::window_pointer::{held_here, point_here};
    let (window, mixer, midi, was) = (
        &screen.window_pointer,
        &screen.mixer_remote,
        &screen.midi_remote,
        screen.pointer_on(),
    );
    if held_here(&input, window.pressed(), window.last_here()) {
        return point_window(screen, &input);
    }
    if let Some(aimed) = to_mixer(&input, |at| mixer.holds(at), was == PointerOn::Mixer) {
        screen.point_on(PointerOn::Mixer);
        window.went_elsewhere(&input);
        return mixer.feed(aimed).map(|pointed| mixer_pointed_json(&pointed));
    }
    if let Some(aimed) = to_midi(&input, |at| midi.holds(at), was == PointerOn::Midi) {
        screen.point_on(PointerOn::Midi);
        window.went_elsewhere(&input);
        return midi.feed(aimed).map(|pointed| midi_pointed_json(&pointed));
    }
    if point_here(&input, window.pressed(), |at| window.over_lanes(at)) {
        return point_window(screen, &input);
    }
    screen.point_on(PointerOn::Arrangement);
    window.went_elsewhere(&input);
    screen
        .agent_pointer
        .feed(input)
        .map(|pointed| pointed_json(&pointed))
        .map_err(|why| why.to_string())
}

/// `input` given to the window's own document as the mouse's events: where
/// it went, what's under it, and the actions the window's handlers ran.
fn point_window(screen: &Screen, input: &timeline_view::PointerInput) -> Result<Value, String> {
    screen.point_on(crate::screen::PointerOn::Window);
    let held = match input {
        timeline_view::PointerInput::Press { held, .. }
        | timeline_view::PointerInput::Move { held, .. }
        | timeline_view::PointerInput::Release { held, .. }
        | timeline_view::PointerInput::Wheel { held, .. } => *held,
        timeline_view::PointerInput::Place { .. } => ::tool::Held::default(),
    };
    let (delivered, committed) = screen.hearing(|| screen.window_pointer.feed(input, held));
    let delivered = delivered?;
    let point = |(x, y): (f64, f64)| json!([(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0]);
    let under: serde_json::Map<String, Value> = delivered.under.into_iter().map(|(name, value)| (name, json!(value))).collect();
    Ok(json!({
        "on": "window",
        "from": delivered.from.map(point),
        "at": point(delivered.at),
        "under": under,
        "committed": committed,
    }))
}

/// `input` as the MIDI editor's, when it's aimed at it: a target of the
/// editor's (`midi.note[pitch=60]`, `note:7`), a window point `over_midi`,
/// or (a move, a release, the wheel with no place of their own) the
/// editor's because the last input was (`was_midi`). None: someone else's.
pub(crate) fn to_midi(
    input: &timeline_view::PointerInput,
    over_midi: impl Fn((f64, f64)) -> bool,
    was_midi: bool,
) -> Option<midi_editor_view::remote::PointerInput> {
    use midi_editor_view::remote::{Aim, PointerInput as Midi};
    use timeline_view::PointerInput;
    use timeline_view_model::pointing::Target;
    let aim = |target: &Target| match target {
        Target::Window { x, y } => Some(Aim::Window { x: *x, y: *y }),
        Target::Anchor(id) => Some(Aim::Anchor(id.clone())),
        // The words split at the first `=`: put back together, then read as the editor's.
        Target::Find { kind, field, value } => Some(Aim::find(kind, &format!("{field}={value}"))),
        Target::Timeline { .. } => None,
    };
    // A target's own: the editor's when it names the editor's, or is a
    // point over it (or, for what follows a press, held there).
    let mine = |aim: &Aim, following: bool| match aim {
        Aim::Window { x, y } => over_midi((*x, *y)) || (following && was_midi),
        _ => aim.is_the_editors(),
    };
    let aimed = |target: Option<&Target>, following: bool| -> Option<Option<Aim>> {
        match target {
            None => was_midi.then_some(None),
            Some(target) => aim(target).filter(|aim| mine(aim, following)).map(Some),
        }
    };
    match input {
        PointerInput::Press { at, held, clicks, .. } => Some(Midi::Press {
            at: aimed(Some(at), false)??,
            held: *held,
            clicks: *clicks,
        }),
        // Where a move goes (the socket places its end first): it follows a press as the move does.
        PointerInput::Place { at } => Some(Midi::Place {
            at: aimed(Some(at), true)??,
        }),
        PointerInput::Move { to, held } => Some(Midi::Move {
            to: aimed(Some(to), true)??,
            held: *held,
        }),
        PointerInput::Release { at, held } => Some(Midi::Release {
            at: aimed(at.as_ref(), true)?,
            held: *held,
        }),
        PointerInput::Wheel { at, lines, held, .. } => Some(Midi::Wheel {
            at: aimed(at.as_ref(), false)?,
            lines: *lines,
            held: *held,
        }),
    }
}

/// What a pointer input did in the MIDI editor, for the asker: each
/// committed edit by its action's name.
fn midi_pointed_json(pointed: &midi_editor_view::remote::Pointed) -> Value {
    let point = |(x, y): (f64, f64)| json!([(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0]);
    json!({
        "on": "midi",
        "from": pointed.from.map(point),
        "at": point(pointed.at),
        "committed": pointed.committed.iter().map(|edit| midi_action(edit.clone()).name().to_string()).collect::<Vec<_>>(),
        "dragging": pointed.dragging,
    })
}

/// A MIDI editor's edit as the named action it is.
pub(crate) fn midi_action(edit: midi_editor_view::Edit) -> actions::Action {
    match edit {
        midi_editor_view::Edit::Item(action) => actions::Action::MidiItem(action),
        midi_editor_view::Edit::Select(action) => actions::Action::MidiSelection(action),
        midi_editor_view::Edit::View(action) => actions::Action::MidiEditor(action),
        midi_editor_view::Edit::Names(action) => actions::Action::NoteMap(action),
        midi_editor_view::Edit::Hear(action) => actions::Action::MidiAudition(action),
        // As the title bar's button for it.
        midi_editor_view::Edit::Open(_) => actions::Action::Dock(workspace::DockAction::TogglePanelKind {
            kind: crate::screen::EDITOR.to_owned(),
        }),
    }
}

/// `input` as the mixer's, when it's aimed at the mixer: a target of the
/// mixer's, a window point `over_mixer`, or (a move, a release, the wheel
/// with no place of their own) the mixer's because the last input was
/// (`was_mixer`). None: the arrangement's.
pub(crate) fn to_mixer(
    input: &timeline_view::PointerInput,
    over_mixer: impl Fn((f64, f64)) -> bool,
    was_mixer: bool,
) -> Option<mixer_view::remote::PointerInput> {
    use mixer_view::remote::{Aim, PointerInput as Mixer};
    use timeline_view::PointerInput;
    use timeline_view_model::pointing::Target;
    let aim = |target: &Target| match target {
        Target::Window { x, y } => Some(Aim::Window { x: *x, y: *y }),
        Target::Anchor(id) => Some(Aim::Anchor(id.clone())),
        Target::Find { kind, field, value } => Some(Aim::Find {
            kind: kind.clone(),
            field: field.clone(),
            value: value.clone(),
        }),
        Target::Timeline { .. } => None,
    };
    // A target's own: the mixer's when it names the mixer's, or is a
    // point over its strips (or, for what follows a press, held there).
    let mine = |aim: &Aim, following: bool| match aim {
        Aim::Window { x, y } => over_mixer((*x, *y)) || (following && was_mixer),
        _ => aim.is_the_mixers(),
    };
    let aimed = |target: Option<&Target>, following: bool| -> Option<Option<Aim>> {
        match target {
            None => was_mixer.then_some(None),
            Some(target) => aim(target).filter(|aim| mine(aim, following)).map(Some),
        }
    };
    match input {
        PointerInput::Press { at, held, button, clicks } => Some(Mixer::Press {
            at: aimed(Some(at), false)??,
            held: *held,
            button: *button,
            clicks: *clicks,
        }),
        // Where a move goes (the socket places its end first): it follows a press as the move does.
        PointerInput::Place { at } => Some(Mixer::Place {
            at: aimed(Some(at), true)??,
        }),
        PointerInput::Move { to, held } => Some(Mixer::Move {
            to: aimed(Some(to), true)??,
            held: *held,
        }),
        PointerInput::Release { at, held } => Some(Mixer::Release {
            at: aimed(at.as_ref(), true)?,
            held: *held,
        }),
        PointerInput::Wheel { at, lines, across, .. } => Some(Mixer::Wheel {
            at: aimed(at.as_ref(), false)?,
            lines: lines + across,
        }),
    }
}

/// What a pointer input did on the mixer, for the asker.
fn mixer_pointed_json(pointed: &mixer_view::remote::Pointed) -> Value {
    let point = |(x, y): (f64, f64)| json!([(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0]);
    json!({
        "on": "mixer",
        "from": pointed.from.map(point),
        "at": point(pointed.at),
        "committed": pointed.committed,
    })
}

/// What a pointer input did, for the asker: where it went (window points),
/// what the tools committed, and what's held and in the middle of after it.
fn pointed_json(pointed: &timeline_view::Pointed) -> Value {
    let point = |(x, y): (f64, f64)| json!([(x * 10.0).round() / 10.0, (y * 10.0).round() / 10.0]);
    json!({
        "from": pointed.from.map(point),
        "at": point(pointed.at),
        "committed": pointed.committed.iter().map(|act| format!("{act:?}")).collect::<Vec<_>>(),
        "holding": pointed.holding.map(|tool| format!("{tool:?}")),
        "gesture": pointed.gesture.as_ref().map(|gesture| serde_json::to_value(gesture).unwrap_or_else(|_| json!(format!("{gesture:?}")))),
    })
}

/// `[x, y]`.
fn point_of(value: &Value) -> Option<(f64, f64)> {
    Some((value.get(0)?.as_f64()?, value.get(1)?.as_f64()?))
}

/// The keys a pointing holds, by name.
fn held_named(keys: &[String]) -> Result<::tool::Held, String> {
    let mut held = ::tool::Held::default();
    for key in keys {
        match key.to_lowercase().as_str() {
            "shift" => held.shift = true,
            "ctrl" | "control" => held.ctrl = true,
            "alt" | "option" => held.alt = true,
            "meta" | "cmd" | "command" | "super" => held.meta = true,
            other => return Err(format!("{other} isn't a key held with the pointer: shift, ctrl, alt or meta")),
        }
    }
    Ok(held)
}

/// A pointer button by name (none: the left).
fn button_named(button: Option<&str>) -> Result<::tool::Button, String> {
    match button.map(str::to_lowercase).as_deref() {
        None | Some("left") => Ok(::tool::Button::Left),
        Some("middle") => Ok(::tool::Button::Middle),
        Some("right") => Ok(::tool::Button::Right),
        Some("back") => Ok(::tool::Button::Back),
        Some("forward") => Ok(::tool::Button::Forward),
        Some(other) => Err(format!("{other} isn't a pointer button: left, middle or right")),
    }
}

impl Host {
    /// `answer`, once `window` has done what the audio editor's `action`
    /// asked of the engine: whoever asked may undo, save or export next, so
    /// they hear of it when it's in the song. What was refused on the way is
    /// the answer.
    fn when_done(&self, window: usize, action: &actions::Action, answer: Option<Value>) -> Result<Option<Value>, Refusal> {
        let refuse = |why: String| {
            Err(Refusal::Action(ActionError::BadArguments {
                name: action.name().to_string(),
                why,
            }))
        };
        let began = Instant::now();
        while began.elapsed() < WORKED_OUT_WITHIN {
            match self.ask(window, Ask::Working) {
                Some(Answer::Working(0, None)) => return Ok(answer),
                Some(Answer::Working(0, Some(why))) => return refuse(why),
                Some(_) => std::thread::sleep(LOOKED_AT_EVERY),
                None => return refuse(format!("window {window} didn't answer within {WINDOW_ANSWERS_WITHIN:?}")),
            }
        }
        refuse(format!("not done within {WORKED_OUT_WITHIN:?}: it goes on"))
    }
}

/// Whether the engine listens to the song (or searches the disk) before
/// `action` is done: asked on the asker's thread, never the window's, which
/// would stand still until then. The window follows what it changes.
fn waits_on_the_song(action: &actions::Action) -> bool {
    use actions::Action;
    use reference_compare::ReferenceAction;
    matches!(
        action,
        Action::GainStaging(gain_staging::GainStagingAction::MatchLoudness(gain_staging::MatchLoudness {
            dry_run: true,
            ..
        })) | Action::MediaFinding(_)
            | Action::Reference(ReferenceAction::Match { .. })
    )
}

/// These need the window's document, but can do their work on the
/// socket thread. In particular a full project can be megabytes of JSON.
fn runs_apart(action: &actions::Action) -> bool {
    use actions::{Action, read::ReadAction};
    matches!(
        action,
        Action::Read(ReadAction::GetProject)
            | Action::ProjectHistory(history::HistoryAction::RestoreHistory { .. })
            | Action::GainStaging(_)
            | Action::Edit(_)
            | Action::EffectSettings(_)
            | Action::EditRead(_)
            | Action::Arrange(_)
            | Action::ArrangeRead(_)
            | Action::ReviewRead(_)
            | Action::Listen(_)
            | Action::MixCheck(_)
    )
}

#[test]
fn a_full_project_request_is_never_encoded_in_a_window_frame() {
    let read = actions::Action::Read(actions::read::ReadAction::GetProject);
    assert!(runs_apart(&read));
    assert!(!waits_on_the_song(&read));
}

impl Host {
    /// `request` in `window`, or wherever it belongs.
    fn run_here(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        // An effect or a parameter nothing here has is refused before it runs.
        if self.windows == 0 {
            self.engine.check_from_outside(&request.action)?;
            self.engine.within_its_range(&request.action)?;
            return self.engine.run(request);
        }
        let window = window.unwrap_or(0).min(self.windows - 1);
        let name = request.action.name().to_string();
        let unanswered = || {
            Err(Refusal::Action(ActionError::BadArguments {
                name: name.clone(),
                why: format!("window {window} didn't take it in within {WINDOW_ANSWERS_WITHIN:?}"),
            }))
        };
        if matches!(request.action, actions::Action::Effects(_)) {
            // Against the window's chains, where it will run: they may hold
            // edits the engine hasn't yet (a step still open), and a block
            // the engine doesn't know is one it can't refuse a parameter of.
            let Some(Answer::Chains(chains)) = self.ask(window, Ask::Chains) else {
                return unanswered();
            };
            self.engine.check_from_outside_on(&chains, &request.action)?;
        }
        self.engine.within_its_range(&request.action)?;
        if crate::screen::needs_written_song(&request.action)
            || matches!(request.action, actions::Action::Read(actions::read::ReadAction::GetProject))
        {
            let started = Instant::now();
            let mut opened = None;
            loop {
                let Some(Answer::HistoryReady(song, pending)) =
                    self.ask(window, Ask::HistoryReady(crate::screen::wait_for_disk(&request.action)))
                else {
                    return unanswered();
                };
                if *opened.get_or_insert(song) != song {
                    return Err(ActionError::BadArguments {
                        name,
                        why: "Another song was opened while waiting for the last edit".into(),
                    }
                    .into());
                }
                match pending {
                    Ok(false) => break,
                    Ok(true) if started.elapsed() < WORKED_OUT_WITHIN => std::thread::sleep(LOOKED_AT_EVERY),
                    Ok(true) => return unanswered(),
                    Err(why) => return Err(ActionError::BadArguments { name, why: why.into() }.into()),
                }
            }
        }
        if matches!(request.action, actions::Action::Macros(macros::MacroAction::ReviewMacro { .. })) {
            return Err(Refusal::Macros(macros::MacroError::PersonReviews));
        }
        if waits_on_the_song(&request.action) {
            return self.engine.run(request);
        }
        // An edit the engine works out is the window's to make (its undo
        // takes it back), on this thread rather than between its frames; a
        // read is of the same copy, so it sees the edit before it. What
        // listens to the song takes as long as the song may: the window
        // goes on drawing, and answering, meanwhile.
        let edit = crate::meter::EditTime::begin(&request.action);
        let answer = if runs_apart(&request.action) {
            let edits = matches!(
                request.action,
                actions::Action::Edit(_)
                    | actions::Action::EffectSettings(_)
                    | actions::Action::Arrange(_)
                    | actions::Action::GainStaging(_)
                    | actions::Action::ProjectHistory(history::HistoryAction::RestoreHistory { .. })
            );
            self.ask(window, Ask::Apart(self.engine.clone(), request.action.needs(), edits))
        } else {
            self.ask_timed(window, Ask::Run(request.clone()), edit)
        };
        let ran = match answer {
            // Hand the token to the window until publication. The socket can
            // then wait for disk without refusing undo of an already visible step.
            Some(Answer::Apart(apart, at_work)) => {
                let ran = apart?.run(request.action);
                if let Some(before) = ran.stepped_from {
                    match self.ask_timed(window, Ask::Stepped(ran.song, before, ran.called, at_work), edit) {
                        Some(Answer::Stepped) => {}
                        Some(Answer::Ran(Ok(Some(said)))) => return ran.answer.map(|answer| Some(beside(answer, &said))),
                        _ => return unanswered(),
                    }
                }
                return ran.answer;
            }
            Some(Answer::Ran(ran)) => ran,
            _ => return unanswered(),
        };
        match ran {
            // Not the window's: the engine's (renders, listens, the set).
            Err(Refusal::Action(ActionError::NotServed { .. })) if !request.action.is_document_edit() => self.engine.run(request),
            Ok(answer)
                if matches!(
                    request.action,
                    actions::Action::AudioEditor(_) | actions::Action::Macros(macros::MacroAction::RunMacro { .. })
                ) =>
            {
                self.when_done(window, &request.action, answer)
            }
            ran => ran,
        }
    }
}

impl agent_socket::Host for Host {
    fn passes(&self) -> Option<Arc<Passes>> {
        Some(self.inbox.passes().clone())
    }

    fn acting(&self, agent: &Agent) -> Option<Box<dyn agent_socket::Host>> {
        Some(Box::new(Host {
            who: Some(agent.clone()),
            ..self.clone()
        }))
    }

    fn held(&self, name: &str, action: Option<&actions::Action>) -> Option<Refusal> {
        self.engine.held_from_agents(name, action)
    }

    fn settings(&self, args: &Value) -> Result<Value, String> {
        crate::settings::serve(&self.engine, args)
    }
    fn deliver_album(&self, args: &Value) -> Result<Value, String> {
        let prepared = self.engine.prepared_album().ok_or("Prepare the album first")?;
        let name = args["album"].as_str().ok_or("Expected album name")?;
        let folder = args["folder"].as_str().ok_or("Expected output folder")?;
        let artist = args["artist"].as_str().unwrap_or_default();
        let ceiling = match args.get("ceiling") {
            None => -1.,
            Some(v) => v.as_f64().ok_or("Expected ceiling in dBTP")?,
        };
        let result = studio_engine::delivery::export_album(&prepared, folder.as_ref(), name, artist, ceiling)?;
        Ok(json!(result))
    }

    fn master_history(&self) -> Result<Value, String> {
        use project::Project;
        let song = self.engine.project.state();
        Ok(json!(crate::master_history::measure(
            &self.engine,
            &song.tempo,
            render::Range::WholeSong,
            Default::default(),
            |_| {}
        )?))
    }
    fn align_tracks(&self, window: Option<usize>, args: &Value) -> Result<Value, String> {
        use project::Project;
        let window = window.unwrap_or(0);

        let before = if self.windows == 0 {
            self.engine.project.state()
        } else if let Some(Answer::InsertSong(song)) = self.ask(window, Ask::InsertSong) {
            *song
        } else {
            return Err("Window unavailable".into());
        };
        let (report, actions) = crate::align::requested(&self.engine, &before, args)?;
        if actions.is_empty() {
            return Ok(report);
        }

        if self.windows == 0 {
            if self.engine.project.state() != before {
                return Err("Song changed during alignment".into());
            }
            self.engine
                .run_batch(actions::Batch {
                    by: session::Author::LOCAL,
                    actions,
                    label: Some("Align microphones".into()),
                    if_revision: None,
                })
                .map_err(|why| format!("{why:?}"))?;
        } else {
            let Some(Answer::Ran(done)) = self.ask(window, Ask::Inserts(Box::new(before), actions)) else {
                return Err("Window unavailable or song changed".into());
            };
            let done = done.map_err(|why| why.to_string())?;
            return Ok(beside(Some(report), &done.unwrap_or_default()));
        }
        Ok(report)
    }

    fn recorded_tempo(&self, window: Option<usize>, args: &Value) -> Result<Value, String> {
        use project::Project;
        let window = window.unwrap_or(0);
        let before = if self.windows == 0 {
            self.engine.project.state()
        } else if let Some(Answer::InsertSong(song)) = self.ask(window, Ask::InsertSong) {
            *song
        } else {
            return Err("Window unavailable".into());
        };
        let (answer, actions) = crate::recorded_tempo::requested(&self.engine, &before, args)?;
        if actions.is_empty() {
            return Ok(answer);
        }
        let actions: Vec<actions::Action> = actions
            .into_iter()
            .map(crate::studio::named)
            .collect::<Option<_>>()
            .ok_or("The map holds an edit with no name")?;
        if self.windows == 0 {
            if self.engine.project.state() != before {
                return Err("Song changed while listening. Its tempo is as it was".into());
            }
            let batch = actions::Batch {
                by: session::Author::LOCAL,
                actions,
                label: Some("Tempo from the recording".into()),
                if_revision: None,
            };
            self.engine.run_batch(batch).map_err(|why| format!("{why:?}"))?;
            return Ok(answer);
        }
        let Some(Answer::Ran(done)) = self.ask(window, Ask::Inserts(Box::new(before), actions)) else {
            return Err("Window unavailable or song changed".into());
        };
        let done = done.map_err(|why| why.to_string())?;
        Ok(beside(Some(answer), &done.unwrap_or_default()))
    }

    fn insert_media(&self, window: Option<usize>, args: &Value) -> Result<Value, String> {
        use project::Project;
        let window = window.unwrap_or(0);
        self.engine.home_for_media(self.engine.document())?;
        let before = if self.windows == 0 {
            self.engine.project.state()
        } else if let Some(Answer::InsertSong(song)) = self.ask(window, Ask::InsertSong) {
            *song
        } else {
            return Err("Window unavailable".into());
        };
        let actions = crate::insert_media::requested(&self.engine, &before, args)?;
        let count = actions.len();
        if self.windows == 0 {
            if self.engine.project.state() != before {
                return Err("Song changed during import".into());
            }
            self.engine
                .run_batch(actions::Batch {
                    by: session::Author::LOCAL,
                    actions,
                    label: Some("Insert media".into()),
                    if_revision: None,
                })
                .map_err(|why| format!("{why:?}"))?;
        } else {
            let Some(Answer::Ran(done)) = self.ask(window, Ask::Inserts(Box::new(before), actions)) else {
                return Err("Window unavailable or song changed".into());
            };
            let done = done.map_err(|why| why.to_string())?;
            return Ok(beside(Some(json!({"edits":count})), &done.unwrap_or_default()));
        }
        Ok(json!({"edits":count}))
    }

    fn transfer_items(&self, window: Option<usize>, args: &Value) -> Result<Value, String> {
        use project::Project;
        let before = if self.windows == 0 {
            self.engine.project.state()
        } else if let Some(Answer::InsertSong(song)) = self.ask(window.unwrap_or(0), Ask::InsertSong) {
            *song
        } else {
            return Err("Window unavailable".into());
        };
        use std::hash::{DefaultHasher, Hash, Hasher};
        let path = args["path"].as_str().ok_or("Choose a source session")?;
        let source = crate::mix_transfer::load(path)?;
        let mapping = serde_json::from_value(args.get("mapping").cloned().unwrap_or(json!({}))).map_err(|e| e.to_string())?;
        let archive: Vec<track::TrackId> =
            serde_json::from_value(args.get("archive").cloned().unwrap_or(json!([]))).map_err(|e| e.to_string())?;
        let plan = if let Some(options) = args.get("mix") {
            crate::mix_transfer::mapped_mix(&source, &before, &mapping, options.clone())?
        } else {
            crate::mix_transfer::items::plan(&source, &before, path, &mapping, &archive)?
        };
        let mut hash = DefaultHasher::new();
        serde_json::to_vec(&before).map_err(|e| e.to_string())?.hash(&mut hash);
        serde_json::to_vec(&plan.actions).map_err(|e| e.to_string())?.hash(&mut hash);
        let token = format!("{:016x}", hash.finish());
        let mut report = json!({"applied":false,"confirm":token,"preview":plan.notices,"changes":plan.actions.len()});
        if let Some(confirm) = args.get("confirm") {
            if confirm.as_str() != Some(&token) || plan.actions.is_empty() {
                return Err("Nothing to apply or preview changed. Preview again".into());
            }
            let actions = plan
                .actions
                .into_iter()
                .map(crate::studio::named)
                .collect::<Option<Vec<_>>>()
                .ok_or("Unsupported item edit")?;
            if self.windows == 0 {
                if self.engine.project.state() != before {
                    return Err("Song changed. Preview again".into());
                }
                self.engine
                    .run_batch(actions::Batch {
                        by: session::Author::LOCAL,
                        actions,
                        label: Some(
                            if args.get("mix").is_some() {
                                "Bring in a mix"
                            } else {
                                "Copy track items"
                            }
                            .into(),
                        ),
                        if_revision: None,
                    })
                    .map_err(|e| format!("{e:?}"))?;
            } else {
                let Some(Answer::Ran(done)) = self.ask(window.unwrap_or(0), Ask::Inserts(Box::new(before), actions)) else {
                    return Err("Window unavailable or song changed. Preview again".into());
                };
                let done = done.map_err(|e| e.to_string())?;
                report = beside(Some(report), &done.unwrap_or_default());
            }
            report["applied"] = json!(true);
        }
        Ok(report)
    }

    fn replace_inserts(&self, window: Option<usize>, args: &Value) -> Result<Value, String> {
        use project::Project;
        // A previous replacement can still be on its way to the graph.
        // Plan and commit against the same window's document.
        let before = if self.windows == 0 {
            self.engine.project.state()
        } else if let Some(Answer::InsertSong(song)) = self.ask(window.unwrap_or(0), Ask::InsertSong) {
            *song
        } else {
            return Err("Window unavailable".into());
        };
        let folder = self.engine.session_folder();
        if let Some(asked) = args.get("suggest_drums") {
            let (found, heard) = crate::replace::kit::suggest::closest(&before, asked, &folder.unwrap_or_default())?;
            return Ok(json!({"closest": found, "heard": heard}));
        }
        // One action: applied at once, unless only a preview was asked for.
        let mut at_once = false;
        let (plan, label) = if let Some(asked) = args.get("swap_drums") {
            let (plan, preview) =
                crate::replace::kit::swap::plan(&before, asked, folder.as_deref().unwrap_or(Path::new("")), folder.is_some())?;
            at_once = !preview;
            (plan, "Swap drum samples")
        } else if let Some(kit) = args.get("kit") {
            (
                crate::replace::kit::build(&before, kit, &self.engine.session_folder().unwrap_or_default())?,
                "Kit on the hits",
            )
        } else {
            let choice: crate::replace::Choice = serde_json::from_value(args.clone()).map_err(|e| format!("Invalid selection {e}"))?;
            if choice.needs_missing() {
                // Only the socket worker can wait for the current graph.
                self.engine
                    .wait_for_plugins(std::time::Duration::from_secs(10))
                    .map_err(|e| e.to_string())?;
            }
            (crate::replace::plan(&self.engine, &before, &choice)?, "Replace inserts")
        };
        let mut report = plan.report();
        if at_once || args.get("confirm").is_some() {
            if !at_once && args["confirm"].as_str() != Some(&plan.token) || plan.actions.is_empty() {
                return Err("Nothing to apply or preview changed. Preview again".into());
            }
            let actions = plan.actions;
            if self.windows == 0 {
                if self.engine.project.state() != before {
                    return Err("Song changed. Preview again".into());
                }
                self.engine
                    .run_batch(actions::Batch {
                        by: session::Author::LOCAL,
                        actions,
                        label: Some(label.into()),
                        if_revision: None,
                    })
                    .map_err(|e| format!("{e:?}"))?;
            } else {
                let Some(Answer::Ran(done)) = self.ask(window.unwrap_or(0), Ask::Inserts(Box::new(before), actions)) else {
                    return Err("Window unavailable or song changed. Preview again".into());
                };
                let done = done.map_err(|e| e.to_string())?;
                report = beside(Some(report), &done.unwrap_or_default());
            }
            report["applied"] = json!(true);
        }
        Ok(report)
    }

    fn freeze(&self, window: Option<usize>, track: u64, tail: Option<f64>) -> Result<Value, String> {
        use project::Project;
        let by = session::Author::LOCAL;
        let track = track::TrackId(track);
        let before = self.engine.project.state();
        let action = crate::freeze::edit(&self.engine, &before, track, tail)?;
        let mut losses = None;
        let mut said = Value::Null;
        let id = match &action {
            item::ItemAction::AddItem { item } => {
                if let Some(item::KindValue::Text(text)) = item.data.get("freeze_losses") {
                    losses = Some(text.clone());
                }
                item.id
            }
            item::ItemAction::RemoveItem { id } => *id,
            _ => return Err("Unexpected freeze edit".into()),
        };
        if self.windows == 0 {
            self.run(window, Request { by, action: action.into() }).map_err(|e| e.to_string())?;
        } else {
            match self.ask(window.unwrap_or(0), Ask::Freeze(Box::new(before), action)) {
                Some(Answer::Ran(done)) => {
                    said = done.map_err(|e| e.to_string())?.unwrap_or_default();
                }
                Some(Answer::Changed) => return Err("Window changed during freeze. Original kept".into()),
                _ => return Err("No reply from freeze window".into()),
            }
        }
        let done = json!({"track":track,"item":id,"frozen":tail.is_some(),"losses":losses});
        Ok(beside(Some(done), &said))
    }

    fn run(&self, window: Option<usize>, request: Request) -> Result<Option<Value>, Refusal> {
        let done = (self.who.is_some() && self.windows > 0).then(|| request.action.clone());
        let ran = self.engine.run_for_agent(None, request, |request| self.run_here(window, request));
        if let (Some(done), Ok(_)) = (done, &ran) {
            // Drawn on the window's next turn: nothing waits for it.
            let window = window.unwrap_or(0).min(self.windows - 1);
            drop(self.inbox.put_by(self.who.clone(), window, Ask::Did(done), None, None));
        }
        ran
    }

    /// Another song (or the open one, by name): the engine's, never a
    /// window's (a window holds the open song alone).
    fn run_on(&self, song: &str, request: Request) -> Result<Option<Value>, Refusal> {
        self.engine
            .run_for_agent(Some(song), request, |request| self.engine.run_on(song, request))
    }

    fn windows(&self) -> Value {
        let described: Vec<Value> = (0..self.windows)
            .filter_map(|window| match self.ask(window, Ask::Describe) {
                Some(Answer::Described(value)) => Some(value),
                _ => None,
            })
            .collect();
        Value::Array(described)
    }

    fn look(&self, window: Option<usize>, look: Look) -> Result<Value, String> {
        if self.windows == 0 {
            return Err("no window is open: there's nothing to look at".into());
        }
        let window = window.unwrap_or(0).min(self.windows - 1);
        let began = Instant::now();
        // The window's own presented frame, where it's on screen.
        // A size asked for, presses, a view framed as asked: drawn from its
        // state, not the frame.
        let as_it_is = look.press.is_empty() && look.width.is_none() && !look.framing.asks();
        let live = match (&self.shots, look.picture && as_it_is) {
            (Some(socket), true) => Some(shot(socket, &window_id(window))?),
            _ => None,
        };
        let (scale, size) = match &live {
            Some(Shot { picture, scale, .. }) => (
                *scale,
                (
                    (f64::from(picture.width) / scale).round() as u32,
                    (f64::from(picture.height) / scale).round() as u32,
                ),
            ),
            None => (1.0, (look.width.unwrap_or(HEADLESS_SIZE.0), look.height.unwrap_or(HEADLESS_SIZE.1))),
        };
        let shot_took = began.elapsed();
        // The state drawn again: the elements, an anchor's box, and the
        // picture itself where there's no live one.
        let needs_tree = look.elements || look.anchor.is_some() || look.at.is_some() || !look.press.is_empty();
        let only_views = look.views && !look.picture && as_it_is;
        let drawn = if needs_tree || (live.is_none() && !only_views) {
            let density = look.density.map_or(1.0, |density| density.clamp(1.0, 4.0) as f32);
            Some(self.draw(window, Drawing { size, density }, live.is_none() && look.picture, &look)?)
        } else {
            None
        };
        if let (Some(anchor), Some(drawn)) = (&look.anchor, &drawn)
            && drawn.anchor.is_none()
        {
            return Err(format!(
                "nothing on screen matches {anchor} (studio.look with elements: true lists what is)"
            ));
        }
        // Where the pixels came from, as app-shell says.
        let (source, why) = match &live {
            Some(shot) => (shot.source.clone(), shot.why.clone()),
            None => ("drawn from its state".to_owned(), None),
        };
        let described = match self.ask(window, Ask::Describe) {
            Some(Answer::Described(described)) => described,
            _ => Value::Null,
        };
        let picture = live
            .map(|shot| shot.picture)
            .or_else(|| drawn.as_ref().and_then(|drawn| drawn.picture.clone()));
        let crop = look.crop.or_else(|| drawn.as_ref().and_then(|drawn| drawn.anchor));
        let mut seen = json!({
            "window": window,
            "id": described["id"],
            "title": described["title"],
            "size": [size.0, size.1],
            "scale": scale,
            "screenset": drawn.as_ref().and_then(|drawn| drawn.screenset.clone()).or_else(|| described["screenset"].as_str().map(str::to_owned)),
            "source": source,
            "why": why,
            "crop": crop,
        });
        if let Some(picture) = picture {
            let encode = Instant::now();
            let picture = match crop {
                Some(points) => crop_to(&picture, points, scale)?,
                None => picture,
            };
            let picture = match look.scale.filter(|s| *s > 0.0 && *s < 1.0) {
                Some(factor) => scaled(&picture, factor),
                None => picture,
            };
            seen["width"] = json!(picture.width);
            seen["height"] = json!(picture.height);
            seen["png_base64"] = json!(base64::engine::general_purpose::STANDARD.encode(png(&picture)));
            seen["took_ms"] = json!({
                "shot": ms(shot_took),
                "drawn": drawn.as_ref().map(|drawn| ms(drawn.took)),
                "crop_scale_encode": ms(encode.elapsed()),
            });
        }
        if let Some(drawn) = &drawn
            && !drawn.pressed.is_empty()
        {
            seen["pressed"] = Value::Array(drawn.pressed.clone());
        }
        if let Some(under) = drawn.as_ref().and_then(|drawn| drawn.under.clone()) {
            seen["under"] = under;
        }
        if look.views
            && let Some(Answer::Described(views)) = self.ask(window, Ask::Views)
        {
            seen["views"] = views["views"].clone();
            seen["themes"] = views["themes"].clone();
        }
        if look.elements
            && let Some(drawn) = drawn
        {
            seen["elements"] = Value::Array(drawn.elements);
        }
        Ok(seen)
    }

    /// The steps done in turn by the pointer in the window's arrangement
    /// its mixer or its MIDI editor (`point_in`), on the window on screen (never a copy): each taken in on the
    /// window's next frame and given to what the mouse's events go
    /// through, a move spread over its time. Stops at the first step that
    /// can't be done, with what was done before it.
    fn point(&self, window: Option<usize>, pointing: Pointing) -> Result<Value, String> {
        if self.windows == 0 {
            return Err("no window is open: there's nothing to point in".into());
        }
        let window = window.unwrap_or(0).min(self.windows - 1);
        let held = held_named(&pointing.held)?;
        let began = Instant::now();
        let mut steps = Vec::new();
        for step in pointing.steps {
            match self.point_step(window, step, held) {
                Ok(done) => steps.push(done),
                Err(why) if steps.is_empty() => return Err(why),
                Err(why) => {
                    steps.push(json!({ "error": why }));
                    break;
                }
            }
        }
        let committed: Vec<Value> = steps
            .iter()
            .flat_map(|step| step["committed"].as_array().cloned().unwrap_or_default())
            .collect();
        Ok(json!({ "window": window, "steps": steps, "committed": committed, "took_ms": ms(began.elapsed()) }))
    }
}

fn ms(took: Duration) -> f64 {
    (took.as_secs_f64() * 10_000.0).round() / 10.0
}

/// A window's picture from app-shell's shot: its pixels, its scale, and
/// where they came from (`source`: "presented frame", or "repainted without
/// GPU widgets" with `why`).
struct Shot {
    picture: Picture,
    scale: f64,
    source: String,
    why: Option<String>,
}

/// The window `id` (app-shell's) shot by app-shell, to a file of this
/// process's own, read back.
fn shot(socket: &std::path::Path, id: &str) -> Result<Shot, String> {
    use std::io::{BufRead, BufReader, Write};
    let file = std::env::temp_dir().join(format!("studio-look-{}-{}.png", std::process::id(), nanos()));
    let mut stream =
        std::os::unix::net::UnixStream::connect(socket).map_err(|why| format!("the window's shot socket {}: {why}", socket.display()))?;
    stream
        .set_read_timeout(Some(Duration::from_secs(30)))
        .map_err(|why| why.to_string())?;
    writeln!(stream, "shot {} window {id}", file.display()).map_err(|why| why.to_string())?;
    let mut line = String::new();
    BufReader::new(&stream)
        .read_line(&mut line)
        .map_err(|why| format!("the window's shot: {why}"))?;
    let answer: Value = serde_json::from_str(&line).map_err(|why| format!("the window's shot answered {line:?}: {why}"))?;
    if let Some(error) = answer["error"].as_str() {
        return Err(format!("the window's shot: {error}"));
    }
    let bytes = std::fs::read(&file).map_err(|why| format!("{}: {why}", file.display()));
    // Ours, named for this process and this moment.
    let _ = std::fs::remove_file(&file);
    let picture = decode(&bytes?)?;
    Ok(Shot {
        picture,
        scale: answer["scale"].as_f64().unwrap_or(1.0),
        // An app-shell before b6b6b07 says nothing: it only ever repainted.
        source: answer["source"].as_str().unwrap_or("repainted without GPU widgets").to_owned(),
        why: answer["why"].as_str().map(str::to_owned),
    })
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos())
}

fn decode(bytes: &[u8]) -> Result<Picture, String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::ALPHA);
    let mut reader = decoder.read_info().map_err(|why| format!("the shot isn't a PNG: {why}"))?;
    let mut rgba = vec![0; reader.output_buffer_size()];
    let info = reader
        .next_frame(&mut rgba)
        .map_err(|why| format!("the shot doesn't read: {why}"))?;
    rgba.truncate(info.buffer_size());
    if info.color_type != png::ColorType::Rgba {
        return Err(format!("the shot is {:?}, not RGBA", info.color_type));
    }
    Ok(Picture {
        width: info.width,
        height: info.height,
        rgba,
    })
}

/// What a window is drawn again at: its size (points) and how many pixels
/// a point its pictures have.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Drawing {
    pub(crate) size: (u32, u32),
    pub(crate) density: f32,
}

/// What a drawing answers: its pixels, the box `anchor` names, each `press`
/// done first, a view `framing` asks for, and what's `at` a point.
#[derive(Clone, Copy)]
pub(crate) struct Shows<'a> {
    pub(crate) picture: bool,
    pub(crate) anchor: Option<&'a str>,
    pub(crate) press: &'a [String],
    pub(crate) framing: &'a Framing,
    pub(crate) at: Option<[f64; 2]>,
}

/// The window drawn again from its state, at `size` points: its elements
/// and anchors on screen, the box `anchor` names, and, asked for, pixels.
/// On the window's thread (its state isn't `Send`): the window misses
/// frames for as long as this takes (`took`).
///
/// Framed as asked (`crate::framed`), and the window's own view and
/// workspace left as they were: the copy has its screen, not its Studio.
/// Presses are for real, so what they moved stays moved.
pub(crate) fn draw(platform: &Platform, screen: &Screen, drawing: Drawing, shows: Shows<'_>) -> Result<Drawn, String> {
    use dioxus::prelude::*;
    let began = Instant::now();
    let Shows {
        picture,
        anchor,
        press,
        framing,
        at,
    } = shows;
    let found = crate::framed::find(framing, &platform.studio.borrow(), screen.screenset().as_deref())?;
    let _as_it_was = (press.is_empty() || framing.asks()).then(|| crate::framed::AsItWas::of(&platform.studio));
    let (width, height) = (drawing.size.0.clamp(320, 7680), drawing.size.1.clamp(240, 4320));
    let shown = Platform {
        // Drawn, not run: no control, a slot of its own; the window's hub, so
        // what it draws from the engine (peaks, meters, the lights) is there.
        control: None,
        // The window's frames pass the engine's time, not the copy's.
        keeps_time: false,
        screen: Rc::new(RefCell::new(None)),
        screenset: found
            .screenset
            .clone()
            .or_else(|| screen.screenset())
            .unwrap_or_else(|| platform.screenset.clone()),
        ..platform.clone()
    };
    let slot = shown.screen.clone();
    let title = format!("{} — {}", crate::launch::product().name(), platform.studio.borrow().who().name);
    // As the window is: inside the shell (its title bar, the setlist in it),
    // laid out at the window's size (an ultrawide's own layout).
    #[cfg(feature = "window")]
    let vdom = VirtualDom::new_with_props(
        Shelled,
        ShelledProps {
            platform: shown.clone(),
            title,
            size: (f64::from(width), f64::from(height)),
        },
    );
    #[cfg(not(feature = "window"))]
    let vdom = {
        let _ = title;
        VirtualDom::new(crate::screen::App)
    };
    // Still: a drawn frame doesn't advance animations, so the Launcher's
    // pages show as they rest, as the window does once it's settled.
    let vdom = vdom
        .with_root_context(shown)
        .with_root_context(crate::screen::WindowSize(width, height))
        .with_root_context(launcher_view::Still);
    let mut drawn = headless_window::Headless::scaled(vdom, (width, height), drawing.density, 0.0);
    drawn.frame_cost(0.0);
    drawn.settle(0.0);
    let handles = slot.borrow().clone().ok_or("the window didn't build")?;
    // One frame of the window's own: what it takes from the engine (peaks,
    // the media's details) taken in, then drawn.
    drawn.in_runtime(|| {
        handles.tick();
        // A window looks for it every other second.
        handles.follow_song_name();
    });
    drawn.settle(0.0);
    if framing.asks() {
        drawn.in_runtime(|| found.dress(&handles))?;
        drawn.settle(0.0);
        drawn.in_runtime(|| found.frame(&handles))?;
        drawn.settle(0.0);
    }
    drawn.in_runtime(|| handles.redraw());
    drawn.settle(0.0);
    // What the window finishes on threads of its own (a chart's pages,
    // engraved and painted apart) taken in, as the window has it by the
    // time anyone looks.
    drawn.settle_until_quiet(0.0, Duration::from_millis(400), Duration::from_secs(2));
    let pressed = press.iter().map(|asked| press_in(&mut drawn, (width, height), asked)).collect();
    let tree = [
        handles.geometry.borrow().clone(),
        handles.mixer_geometry.borrow().clone(),
        handles.midi_geometry.borrow().clone(),
    ]
    .into_iter()
    .flatten()
    .fold(drawn.tree(), |tree, geometry| {
        headless_window::with_anchors(tree, &geometry, (width, height))
    });
    let anchor = anchor
        .and_then(|selector| headless_window::find_matching(&tree, selector, Some((width, height))))
        .map(|at| {
            let (x, y, w, h) = tree.elements[at].shown;
            [f64::from(x), f64::from(y), f64::from(w), f64::from(h)]
        });
    let under = at.map(|[x, y]| {
        let studio = platform.studio.borrow();
        crate::framed::under(&tree, handles.geometry.borrow().as_deref(), &studio.project().tempo, (x, y))
    });
    let elements = tree
        .elements
        .iter()
        .filter(|element| element.shown.2 > 0.0 && element.shown.3 > 0.0)
        .map(|element| {
            let attrs: serde_json::Map<String, Value> = element.attrs.iter().map(|(name, value)| (name.clone(), json!(value))).collect();
            let (x, y, w, h) = element.shown;
            json!({ "attrs": attrs, "text": element.text, "rect": [x.round(), y.round(), w.round(), h.round()] })
        })
        .collect();
    let picture = picture.then(|| {
        let pixels = drawn.pixels();
        Picture {
            width: pixels.width,
            height: pixels.height,
            rgba: pixels.rgba,
        }
    });
    Ok(Drawn {
        elements,
        anchor,
        picture,
        screenset: handles.screenset(),
        took: began.elapsed(),
        pressed,
        under,
    })
}

/// `asked` (`selector` or `selector@ms`) pressed in `drawn`, held for its
/// ms (the window kept running meanwhile, on the wall clock), and let go:
/// what it matched and how long the press, the hold and the release took.
/// `selector>dx,dy` is a drag instead: pressed, moved `dx`, `dy` px in
/// [`DRAG_STEPS`], let go, each part timed.
fn press_in(drawn: &mut headless_window::Headless, size: (u32, u32), asked: &str) -> Value {
    let (selector, hold) = match asked.rsplit_once('@') {
        Some((selector, ms)) if ms.parse::<u64>().is_ok() => (selector, ms.parse::<u64>().unwrap_or(0)),
        _ => (asked, 0),
    };
    if let Some((selector, by)) = selector.rsplit_once('>')
        && let Some((dx, dy)) = by
            .split_once(',')
            .and_then(|(dx, dy)| Some((dx.trim().parse::<f32>().ok()?, dy.trim().parse::<f32>().ok()?)))
    {
        return drag_in(drawn, size, asked, selector, (dx, dy));
    }
    let tree = drawn.tree();
    let Some(at) = headless_window::find_matching(&tree, selector, Some(size)) else {
        return json!({ "press": asked, "error": "nothing on screen matches it" });
    };
    let (x, y, w, h) = tree.elements[at].shown;
    let point = (x + w / 2.0, y + h / 2.0);
    let clock = Instant::now();
    let now = |clock: &Instant| clock.elapsed().as_secs_f64() * 1e3;
    let began = Instant::now();
    drawn.down(point, now(&clock));
    drawn.settle(now(&clock));
    let down = began.elapsed();
    while clock.elapsed() < Duration::from_millis(hold) {
        std::thread::sleep(Duration::from_millis(8));
        drawn.settle(now(&clock));
    }
    let up_began = Instant::now();
    drawn.up(point, now(&clock));
    drawn.settle(now(&clock));
    let up = up_began.elapsed();
    drawn.settle_until_quiet(now(&clock), Duration::from_millis(300), Duration::from_secs(3));
    json!({ "press": asked, "at": [point.0.round(), point.1.round()], "down_ms": ms(down), "up_ms": ms(up), "total_ms": ms(began.elapsed()) })
}

/// The moves a drag of [`press_in`] takes between its press and its release.
const DRAG_STEPS: u32 = 10;

/// `selector`'s middle pressed in `drawn`, moved `by` px in [`DRAG_STEPS`]
/// (the window settled after each), and let go: how long the press, each
/// move (the slowest too) and the release took, `asked` named.
fn drag_in(drawn: &mut headless_window::Headless, size: (u32, u32), asked: &str, selector: &str, by: (f32, f32)) -> Value {
    // A point (`x,y`, window px) for what's drawn on a canvas (an item),
    // else the middle of what the selector matches.
    let point = selector
        .split_once(',')
        .and_then(|(x, y)| Some((x.trim().parse::<f32>().ok()?, y.trim().parse::<f32>().ok()?)));
    let from = match point {
        Some(point) => point,
        None => {
            let tree = drawn.tree();
            let Some(at) = headless_window::find_matching(&tree, selector, Some(size)) else {
                return json!({ "press": asked, "error": "nothing on screen matches it" });
            };
            let (x, y, w, h) = tree.elements[at].shown;
            (x + w / 2.0, y + h / 2.0)
        }
    };
    let clock = Instant::now();
    let now = |clock: &Instant| clock.elapsed().as_secs_f64() * 1e3;
    let began = Instant::now();
    drawn.down(from, now(&clock));
    drawn.settle(now(&clock));
    let down = began.elapsed();
    let mut moves = Vec::new();
    for step in 1..=DRAG_STEPS {
        #[expect(clippy::cast_precision_loss, reason = "at most DRAG_STEPS")]
        let part = step as f32 / DRAG_STEPS as f32;
        let to = (from.0 + by.0 * part, from.1 + by.1 * part);
        let moved = Instant::now();
        drawn.move_to(to, true, now(&clock));
        drawn.settle(now(&clock));
        moves.push(moved.elapsed());
    }
    let to = (from.0 + by.0, from.1 + by.1);
    let up_began = Instant::now();
    drawn.up(to, now(&clock));
    drawn.settle(now(&clock));
    let up = up_began.elapsed();
    drawn.settle_until_quiet(now(&clock), Duration::from_millis(300), Duration::from_secs(3));
    let slowest = moves.iter().max().copied().unwrap_or_default();
    json!({
        "press": asked,
        "from": [from.0.round(), from.1.round()],
        "to": [to.0.round(), to.1.round()],
        "down_ms": ms(down),
        "moves_ms": moves.iter().map(|moved| ms(*moved)).collect::<Vec<_>>(),
        "slowest_move_ms": ms(slowest),
        "up_ms": ms(up),
        "total_ms": ms(began.elapsed()),
    })
}

#[cfg(feature = "window")]
use shelled::{Shelled, ShelledProps};

/// A window drawn as the desktop hosts it: in the shell, at its size.
#[cfg(feature = "window")]
mod shelled {
    use dioxus::prelude::*;

    use crate::screen::Platform;

    #[derive(Props, Clone)]
    pub struct ShelledProps {
        pub platform: Platform,
        pub title: String,
        pub size: (f64, f64),
    }

    impl PartialEq for ShelledProps {
        fn eq(&self, other: &Self) -> bool {
            self.title == other.title && self.size == other.size
        }
    }

    #[allow(non_snake_case)]
    pub fn Shelled(props: ShelledProps) -> Element {
        let size = props.size;
        use_context_provider(|| app_shell::ui::ViewportSize(Signal::new(size)));
        rsx! { crate::hosted::Hosted { platform: props.platform.clone(), title: props.title.clone() } }
    }
}

/// `points` (x, y, w, h in the window's points) of `picture` at `scale`
/// pixels a point.
fn crop_to(picture: &Picture, points: [f64; 4], scale: f64) -> Result<Picture, String> {
    let px = |v: f64| (v * scale).round().max(0.0) as u32;
    let (x, y) = (px(points[0]).min(picture.width), px(points[1]).min(picture.height));
    let (w, h) = (px(points[2]).min(picture.width - x), px(points[3]).min(picture.height - y));
    if w == 0 || h == 0 {
        return Err(format!("the region {points:?} is outside the window"));
    }
    let stride = picture.width as usize * 4;
    let mut rgba = Vec::with_capacity(w as usize * h as usize * 4);
    for row in y..y + h {
        let start = row as usize * stride + x as usize * 4;
        rgba.extend_from_slice(&picture.rgba[start..start + w as usize * 4]);
    }
    Ok(Picture { width: w, height: h, rgba })
}

/// `picture` made `factor` as big (0 to 1): each pixel the mean of the box
/// of pixels it stands for.
pub fn scaled(picture: &Picture, factor: f64) -> Picture {
    let width = ((f64::from(picture.width) * factor).round() as u32).max(1);
    let height = ((f64::from(picture.height) * factor).round() as u32).max(1);
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for row in 0..height {
        let (y0, y1) = (
            row * picture.height / height,
            ((row + 1) * picture.height / height).max(row * picture.height / height + 1),
        );
        for column in 0..width {
            let (x0, x1) = (
                column * picture.width / width,
                ((column + 1) * picture.width / width).max(column * picture.width / width + 1),
            );
            let mut sum = [0u64; 4];
            for y in y0..y1.min(picture.height) {
                for x in x0..x1.min(picture.width) {
                    let at = (y as usize * picture.width as usize + x as usize) * 4;
                    for (channel, total) in sum.iter_mut().enumerate() {
                        *total += u64::from(picture.rgba[at + channel]);
                    }
                }
            }
            let count = u64::from((y1.min(picture.height) - y0) * (x1.min(picture.width) - x0)).max(1);
            rgba.extend(sum.iter().map(|total| (total / count) as u8));
        }
    }
    Picture { width, height, rgba }
}

fn png(picture: &Picture) -> Vec<u8> {
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, picture.width, picture.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        // Writing to memory: only a wrong size could fail, and it's the picture's own.
        if let Ok(mut writer) = encoder.write_header() {
            let _ = writer.write_image_data(&picture.rgba);
        }
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_burst_wakes_only_its_window_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::task::{Context, Wake, Waker};
        #[derive(Default)]
        struct Count(AtomicUsize);
        impl Wake for Count {
            fn wake(self: Arc<Self>) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let inbox = Inbox::default();
        let parked = |window| {
            let count = Arc::new(Count::default());
            let waker = Waker::from(count.clone());
            assert!(
                std::pin::pin!(inbox.ready(window))
                    .poll(&mut Context::from_waker(&waker))
                    .is_pending()
            );
            count
        };
        let (first, other) = (parked(1), parked(2));
        for _ in 0..4 {
            drop(inbox.put(1, Ask::Working, None, None));
        }
        assert_eq!(first.0.load(Ordering::Relaxed), 1);
        assert_eq!(other.0.load(Ordering::Relaxed), 0);
        assert!(
            std::pin::pin!(inbox.ready(1))
                .poll(&mut Context::from_waker(Waker::noop()))
                .is_ready()
        );
        assert_eq!(inbox.take(1).len(), 4);
    }

    fn picture(width: u32, height: u32) -> Picture {
        let rgba = (0..width * height).flat_map(|n| [(n % 256) as u8, 0, 0, 255]).collect();
        Picture { width, height, rgba }
    }

    #[test]
    fn a_crop_takes_the_region_at_the_windows_scale() {
        let cropped = crop_to(&picture(8, 4), [1.0, 1.0, 2.0, 1.0], 2.0).unwrap();
        assert_eq!((cropped.width, cropped.height), (4, 2));
        assert_eq!(cropped.rgba[0], 2 * 8 + 2);
        assert!(crop_to(&picture(8, 4), [9.0, 0.0, 1.0, 1.0], 1.0).is_err());
    }

    #[test]
    fn scaling_down_averages_each_box_and_keeps_the_proportions() {
        let half = scaled(&picture(4, 2), 0.5);
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.rgba[0], ((1 + 4 + 5) / 4) as u8);
        let png = png(&half);
        let back = decode(&png).unwrap();
        assert_eq!((back.width, back.height, back.rgba), (2, 1, half.rgba));
    }
}

#[test]
fn only_an_unserved_save_can_be_cancelled() {
    let inbox = Inbox::default();
    let a = Arc::new(());
    let b = Arc::new(());
    let waiting = inbox.put(1, Ask::Working, Some(a.clone()), None);
    let _other = inbox.put(1, Ask::Working, Some(b.clone()), None);
    assert!(inbox.cancel(&a));
    assert!(waiting.recv().is_err());
    let jobs = inbox.take(1);
    assert_eq!(jobs.len(), 1);
    assert!(!inbox.cancel(&b));
}

/// A script told that its edit wasn't taken in makes it again: the first
/// one must not turn up later.
#[test]
fn an_edit_said_not_to_be_taken_in_is_never_made_later() {
    let engine = crate::start_engine(studio_engine::Config {
        output: studio_engine::Output::Offline,
        ..studio_engine::Config::default()
    });
    let host = Host {
        inbox: Inbox::default(),
        windows: 1,
        engine: Arc::new(engine.expect("an offline engine")),
        shots: None,
        who: None,
    };
    let edit = Request {
        by: session::Author::LOCAL,
        action: project::HistoryAction::Undo.into(),
    };
    assert!(host.ask_within(Duration::from_millis(20), 0, Ask::Run(edit), None).is_none());
    assert!(host.inbox.take(0).is_empty(), "the window finds nothing to do when it's back");
}
