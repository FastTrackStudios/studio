//! The engine in the session: its own document (the session folder's
//! history) is a copy on the carrier like any window's, through the
//! engine's own session host (`session-host`, the one its dispatch serves
//! `session.*`, `sync.*` and `connection.*` through). What arrives is taken
//! into it, so the engine plays it and the history keeps it; what the
//! engine is told directly (the command line, HTTP, MCP) goes out to every
//! window on the next frame.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, mpsc};

use setlist::{EntryId, PerformAction, SetlistId};

use carrier::{CarrierRef, Connection, Invite};
use session_link::link::Arrived;
use studio_assembly::ProjectCopy;
use studio_engine::SessionHost as Host;
use studio_engine::{Engine, OnceInPlace, Output};
use sync::SharedDocument as _;

use crate::opening::Coming;

/// The most an offline engine renders at once to catch up: a second.
const MOST_SECONDS: f64 = 1.0;

/// How often the engine's own thread takes in what arrived (when the hub
/// receives apart): well under a frame at 240 Hz.
const APART_EVERY: std::time::Duration = std::time::Duration::from_millis(2);

/// How often the engine's own thread says what the engine has (a window's
/// frames do it every 120, half a second at 240 Hz).
const HEARTBEAT_EVERY_MS: f64 = 500.0;

/// How long until what couldn't be kept here is tried again.
const REFUSED_AGAIN_MS: f64 = 5_000.0;

/// The devices of windows opened later count on from here, past those the
/// program started with (`launch`: one a window) and its made-up people.
const OTHERS_FROM: u64 = 10_000;

/// How long what was done in a window may take to the engine: it looks at a
/// whole other song in well under this.
const ON_ITS_WAY_MS: f64 = 1_500.0;

/// The engine, on the carrier.
pub struct Hub {
    /// Home turned listening by the references on: a set opened to be
    /// performed turns it off.
    pub(crate) listening: bool,
    engine: Arc<Engine>,
    host: Host,
    /// The thread taking in what arrives for the engine, when it's apart
    /// from the window's frames ([`Hub::receive_apart`]).
    apart: Option<Apart>,
    /// Offline, when time was last kept, and the frames owed below one.
    kept: Option<f64>,
    owed: f64,
    rendered: Vec<f32>,
    /// How many seconds the offline engine renders for each second of the
    /// clock: 1, or more where a showcase speeds a recording up.
    speed: f64,
    /// Signal Live on this engine: started at launch (`studio signal`) or
    /// when its screenset is first shown, the same for every window.
    signal_live: crate::signal_live::Rig,
    /// The windows that follow the engine's session to another song.
    following: Following,
    /// The setlists open here, and the one shown.
    sets: crate::sets::Sets,
    /// Each song's outline, by its session folder, read apart.
    outlines: Outlines,
    /// The setlists, the library and the set shown, as their files last
    /// read, apart: what the bar and the switcher show.
    shelf: Shelf,
    /// The 3D stage's panes (`stage_pane`), each its viewer's loopback
    /// port and the universes it shows; and what's routed to them now.
    stages: BTreeMap<String, (u16, Vec<u16>)>,
    routed: Vec<(u16, u16)>,
    /// A session or song opening inside the running windows, apart from
    /// their frames ([`Hub::open_apart`]).
    opening: Option<crate::opening::InWindow>,
    /// The song this app joined, open in another one.
    joined: Option<crate::closed_there::Joined>,
    /// Who waits for it to be over ([`Hub::when_opened`]).
    told: Vec<mpsc::Sender<Result<(), String>>>,
    refused_song: Option<std::sync::mpsc::Receiver<crate::came_back::Unreadable>>,
}

/// How a window gets back into the session: a carrier of its own as
/// `peer`, and the invite it joined by.
pub type Rejoin = Box<dyn Fn(u64) -> Result<(CarrierRef, Invite), String>>;

/// A window following the engine's session, and how its copies read what
/// arrives.
type FollowingWindow = (Rc<RefCell<crate::studio::Studio>>, Reads);

/// How a window's copy of the project reads what arrives from elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reads {
    /// As it's taken in: what a step drew is what it made (headless, a test).
    InPlace,
    /// On a thread of its own, so the window's frames never wait for a read.
    Apart,
}

impl Reads {
    /// A new, empty copy, `peer`'s, for the session to fill.
    fn empty(self, peer: u64) -> ProjectCopy {
        match self {
            Reads::InPlace => studio_assembly::copy(peer),
            Reads::Apart => studio_assembly::copy_reading_apart(peer),
        }
    }

    /// `peer`'s copy with the song `engine` has open in it already; none
    /// when it can't be copied as it is.
    fn of_the_song(self, engine: &Engine, peer: u64) -> Option<ProjectCopy> {
        Some(studio_assembly::local_copy(engine.for_window(peer)?, peer, self == Reads::Apart))
    }
}

/// The copies of a song just opened, made for the windows off their thread.
pub(crate) struct Copies {
    /// The document they're of ([`Engine::session_document`]).
    document: (u64, Option<u64>),
    /// Each window's, by its peer.
    of: BTreeMap<u64, ProjectCopy>,
}

impl Copies {
    /// Each of `windows` its copy of the song `engine` has open now; none
    /// when it can't be copied as it is.
    fn made(engine: &Engine, windows: &[(u64, Reads)]) -> Option<Copies> {
        let _span = tracing::info_span!("windows.copies", windows = windows.len()).entered();
        let document = engine.session_document();
        let made = windows.iter().map(|(peer, reads)| Some((*peer, reads.of_the_song(engine, *peer)?)));
        let of = made.collect::<Option<BTreeMap<_, _>>>()?;
        // Another took its place as they were made: they're of neither.
        (engine.session_document() == document).then_some(Copies { document, of })
    }

    /// The version all of them have.
    fn version(&self) -> Option<sync::Version> {
        self.of.values().next().map(|copy| copy.shared.version())
    }
}

/// The session the engine has open: which document it is, and its song in
/// the setlist.
#[derive(Clone, PartialEq)]
struct Opened {
    /// How many times another document took the open one's place, and its
    /// id (`Engine::session_document`). Not its folder: one read again is
    /// another document, and a song saved for the first time is the same.
    document: (u64, Option<u64>),
    song: Option<(SetlistId, EntryId)>,
}

/// The windows following the engine's session, how each gets a new copy
/// and carrier, and the session (document and song) they follow now.
#[derive(Default)]
struct Following {
    windows: Vec<FollowingWindow>,
    rejoin: Option<Rejoin>,
    session: Option<Opened>,
    /// Counted up whenever what the setlist bar shows changes.
    revision: u64,
    /// How many times the windows have rejoined: each rejoin's carrier is
    /// a peer the session hasn't seen (a carrier's id reused, the old
    /// one's leaving, arriving after, would take the new one off the
    /// engine's list of peers, and it would never be answered).
    rejoins: u64,
    /// How many windows were opened since it started.
    others: u64,
    /// When what the other computer refused was last tried to be kept.
    refused_ms: Option<f64>,
    /// Since when windows about to be filled again have had something the
    /// engine hasn't.
    undone_ms: Option<f64>,
    /// The next song's copies, made already.
    copies: Option<Copies>,
    /// Windows' copies kept beside, each by its author, as they were: not
    /// kept twice while a window can't come back.
    kept: Vec<(u64, sync::Version)>,
    /// Whether the song they have is of somebody else's session, though the
    /// engine has left it since.
    has_joined: bool,
}

impl Hub {
    /// Every strip's levels: the engine's meters, read at the window's pace.
    pub fn levels(&self) -> studio_engine::Meters {
        self.engine.levels()
    }

    /// Put `engine`'s document in the session at `invite`, over `carrier`
    /// (one the app made).
    pub fn new(engine: Arc<Engine>, carrier: CarrierRef, invite: Invite) -> Hub {
        let host = engine.session_host();
        host.attach(carrier, Connection::Joined { invite });
        Hub::on(engine, host)
    }

    /// The engine on its own host as it is: alone, or sharing or joined by
    /// its own `connection.*` actions.
    pub fn alone(engine: Arc<Engine>) -> Hub {
        let host = engine.session_host();
        Hub::on(engine, host)
    }

    fn on(engine: Arc<Engine>, host: Host) -> Hub {
        Hub {
            speed: 1.0,
            engine,
            host,
            kept: None,
            owed: 0.0,
            rendered: Vec::new(),
            apart: None,
            signal_live: crate::signal_live::Rig::default(),
            following: Following::default(),
            sets: crate::sets::Sets::default(),
            outlines: Outlines::default(),
            shelf: Shelf::default(),
            stages: BTreeMap::new(),
            routed: Vec::new(),
            opening: None,
            joined: None,
            told: Vec::new(),
            refused_song: None,
            listening: false,
        }
    }

    /// Its song is `joined` from another app, which may close it.
    pub fn joins(&mut self, joined: crate::closed_there::Joined) {
        self.joined = Some(joined);
    }

    /// Whether this one is in someone else's session: another computer has the
    /// song.
    pub(crate) fn is_away(&self) -> bool {
        self.engine.is_a_copy() || self.engine.is_elsewhere()
    }

    /// Whether they went, and aren't back.
    pub(crate) fn is_on_its_own(&self) -> bool {
        self.host.is_on_its_own()
    }

    /// The song joined from another app, if this one is.
    #[must_use]
    pub fn joined(&self) -> Option<&crate::closed_there::Joined> {
        self.joined.as_ref()
    }

    /// Open something as a load of `name` without holding the windows:
    /// `work` on the engine on a thread of its own, then `then` on the
    /// window's thread, then the windows caught up, stepped each frame
    /// ([`Hub::step_opening`]), the load laid over them as it goes.
    ///
    /// # Errors
    ///
    /// Something is opening already, or there's no thread to open on.
    pub fn open_apart(
        &mut self,
        name: &str,
        opening: loading::Opening,
        work: impl FnOnce(&Engine) -> Result<(), String> + Send + 'static,
        then: crate::opening::Then,
    ) -> Result<(), String> {
        if let Some(going) = &self.opening {
            return Err(format!("{} is still opening", going.name()));
        }
        // What it opened written out for everyone there too (a big song's
        // whole session, most of a second), before the windows follow: the
        // host is locked meanwhile, and following asks it which song this is.
        let host = self.host.clone();
        let work = move |engine: &Arc<Engine>| {
            let opened = work(engine);
            host.announce();
            opened
        };
        self.opening = Some(crate::opening::InWindow::start(&self.engine, name, opening, work, None, then)?);
        Ok(())
    }

    /// Open the song at `path` in place of the one open, as a load of
    /// `name`, without holding the windows: read on a thread of its own, and
    /// as soon as it's the session's document every window is given its copy
    /// and `then` done, on the window's thread ([`Hub::step_opening`]). Its
    /// effects and its audio at the playhead are made meanwhile, and the
    /// rest of its audio after ([`Engine::open_song_in_window`]). `locked`:
    /// the song's folder, and the locks it's to be taken in first.
    ///
    /// # Errors
    ///
    /// Something is opening already, or there's no thread to open on.
    pub fn open_song(
        &mut self,
        name: &str,
        opening: loading::Opening,
        path: std::path::PathBuf,
        locked: Option<(crate::launcher::FolderLocks, std::path::PathBuf)>,
        then: crate::opening::Then,
    ) -> Result<(), String> {
        if let Some(going) = &self.opening {
            return Err(format!("{} is still opening", going.name()));
        }
        let (handing, coming) = self.handing(true);
        let (send, receive) = std::sync::mpsc::channel();
        self.refused_song = Some(receive);
        let host = self.host.clone();
        let work = move |engine: &Arc<Engine>| {
            let open = || {
                let opened = engine.open_song_in_window(&path, handing(engine));
                if let Err(why) = &opened
                    && let Some((reason, history)) = why.refused_song(&path)
                {
                    let folder = if path.is_file() { path.parent().unwrap_or(&path) } else { &path };
                    // A closed window no longer needs the choice.
                    let _ = send.send(crate::came_back::Unreadable {
                        folder: folder.to_path_buf(),
                        reason,
                        history: history.map(Arc::new),
                    });
                }
                host.announce();
                opened.map(drop).map_err(|why| why.to_string())
            };
            match &locked {
                Some((locks, folder)) => locks.opening(folder, open),
                None => open(),
            }
        };
        self.opening = Some(crate::opening::InWindow::start(
            &self.engine,
            name,
            opening,
            work,
            Some(coming),
            then,
        )?);
        Ok(())
    }

    /// For the thread that opens a song: what it does as the song is in
    /// place, which hands every window here its copy (made on a thread of
    /// its own: the engine goes on with the song meanwhile), and where they
    /// arrive.
    fn handing(&self, then_with_them: bool) -> (impl FnOnce(&Arc<Engine>) -> OnceInPlace + Send + 'static, Coming) {
        let host = self.host.clone();
        let windows = self.following.windows.iter();
        let windows: Vec<(u64, Reads)> = windows
            .map(|(studio, reads)| (studio.borrow().who().author.peer(), *reads))
            .collect();
        let (made, copies) = std::sync::mpsc::channel();
        let handing = move |engine: &Arc<Engine>| -> OnceInPlace {
            // With someone else here the song is sent to everyone, as ever.
            let alone = host.others().is_some_and(|others| others as usize <= windows.len());
            let handing = host.hand_over();
            let engine = engine.clone();
            Box::new(move || {
                let copying = std::thread::Builder::new().name("window copies".into()).spawn(move || {
                    let Some(copies) = Copies::made(&engine, &windows) else { return };
                    if alone && let Some(version) = copies.version() {
                        handing.they_have(version);
                    }
                    // Nobody waits for them once the app is closing.
                    let _ = made.send(copies);
                });
                if let Err(why) = copying {
                    tracing::warn!(%why, "no thread for the windows' copies: the song is sent to them");
                }
            })
        };
        (handing, Coming { copies, then_with_them })
    }

    /// The windows take these copies when they follow next.
    pub(crate) fn hand_windows(&mut self, copies: Copies) {
        self.following.copies = Some(copies);
    }

    /// The open going on, one step on (called first in each frame): `Some`
    /// once it's over, with why it failed if it did.
    pub fn step_opening(&mut self, now_ms: f64) -> Option<Result<(), String>> {
        let over = self.stepped_opening(now_ms)?;
        // Whoever asked may have stopped listening.
        self.told.drain(..).for_each(|told| drop(told.send(over.clone())));
        Some(over)
    }

    /// What becomes of the open going on, once it's over.
    pub(crate) fn when_opened(&mut self) -> mpsc::Receiver<Result<(), String>> {
        let (tell, told) = mpsc::channel();
        self.told.push(tell);
        told
    }

    fn stepped_opening(&mut self, now_ms: f64) -> Option<Result<(), String>> {
        match self.opening.take()?.step(self, now_ms) {
            crate::opening::Step::Going(going) => {
                self.opening = Some(going);
                None
            }
            crate::opening::Step::Done(done) => Some(done),
        }
    }

    pub(crate) fn refused_song(&mut self) -> Option<crate::came_back::Unreadable> {
        self.refused_song.take()?.try_recv().ok()
    }

    /// Whether something is opening inside the windows now.
    pub fn opening_in_window(&self) -> bool {
        self.opening.is_some()
    }

    /// What's opening inside the windows now; empty with nothing.
    pub(crate) fn opening_name(&self) -> &str {
        self.opening.as_ref().map_or("", crate::opening::InWindow::name)
    }

    /// Whether the windows still wait for what's opening: the load is laid
    /// over them till they have the song.
    pub fn windows_wait(&self) -> bool {
        self.opening.as_ref().is_some_and(crate::opening::InWindow::windows_wait)
    }

    /// Whether the engine hasn't the song it's opening in place yet: the
    /// windows can't follow it there.
    pub(crate) fn engine_is_opening(&self) -> bool {
        self.opening.as_ref().is_some_and(crate::opening::InWindow::song_is_coming)
    }

    /// Whether the engine's thread is still at an open, the windows with
    /// their copies of it or not.
    fn engine_is_working(&self) -> bool {
        self.opening.as_ref().is_some_and(crate::opening::InWindow::engine_working)
    }

    /// The windows following the engine's session.
    pub fn following_studios(&self) -> Vec<Rc<RefCell<crate::studio::Studio>>> {
        self.following.windows.iter().map(|(studio, _)| studio.clone()).collect()
    }

    /// The 3D stage pane `pane` shows `universes` heard on `port` (or no
    /// more, `None`): each of every pane's universes routed from the
    /// engine's DMX output to its viewer's port, and nothing else of the
    /// viewers' left there (`stage_link::route`).
    pub fn route_stage(&mut self, pane: &str, shows: Option<(u16, Vec<u16>)>) {
        // Reconciled with the outputs as they are every time, not only when
        // what's asked changed: opening another song may set the outputs
        // afresh, and a route taken away there must come back.
        match shows {
            Some(shows) => {
                self.stages.insert(pane.to_owned(), shows);
            }
            None => {
                self.stages.remove(pane);
            }
        }
        let Some(out) = self.engine.dmx_out() else { return };
        use dmx_out::DmxOut as _;
        let mut wanted: Vec<(u16, u16)> = self
            .stages
            .values()
            .flat_map(|(port, universes)| universes.iter().map(move |universe| (*port, *universe)))
            .collect();
        wanted.sort_unstable();
        wanted.dedup();
        for (port, universe) in self.routed.iter().filter(|routed| !wanted.contains(routed)) {
            if let Some(action) = stage_link::route::unroute(&out.outputs(), *universe, stage_link::route::loopback(*port))
                && let Err(why) = out.execute(action)
            {
                tracing::warn!(universe, %why, "the 3D stage: a universe stayed routed");
            }
        }
        self.routed.clear();
        for (port, universe) in wanted {
            match stage_link::route::route(&out.outputs(), universe, stage_link::route::loopback(port)) {
                Some(action) => match out.execute(action) {
                    Ok(()) => self.routed.push((port, universe)),
                    Err(why) => tracing::warn!(universe, %why, "the 3D stage: a universe isn't routed"),
                },
                None => self.routed.push((port, universe)),
            }
        }
    }

    /// The universes routed to the 3D stage's viewers, by port.
    #[must_use]
    pub fn stage_routes(&self) -> &[(u16, u16)] {
        &self.routed
    }

    // ── the setlists, and the windows following the engine's song ───────

    /// Windows rejoin the session through `rejoin` when the engine opens
    /// another song (the app's carrier into its own session).
    pub fn rejoin_with(&mut self, rejoin: Rejoin) {
        self.following.rejoin = Some(rejoin);
    }

    /// The engine is in another session now, whose song may be the one it
    /// had: every window goes there too, through `rejoin`, at once.
    pub fn change_session(&mut self, rejoin: Rejoin, now_ms: f64) {
        self.rejoin_with(rejoin);
        if let Some(session) = &mut self.following.session {
            session.document.0 = session.document.0.wrapping_sub(1);
        }
        self.follow(now_ms);
    }

    /// `studio` follows the engine to every song it opens, its copy of each
    /// reading as `reads` says (as the window's first did).
    pub fn add_window(&mut self, studio: Rc<RefCell<crate::studio::Studio>>, reads: Reads) {
        // Of the engine's song (none known while nothing is in it: said once
        // something is, `follow`).
        studio.borrow().set_document(self.engine.session_document().1);
        self.engine.has_window(studio.borrow().at_window());
        self.following.windows.push((studio, reads));
    }

    /// Another window of `like`'s person, on another device of theirs as the
    /// session counts them: in the session, and following the engine.
    ///
    /// # Errors
    /// The session can't be joined from here.
    pub fn another_window(&mut self, like: &crate::studio::Studio, now_ms: f64) -> Result<Rc<RefCell<crate::studio::Studio>>, String> {
        let rejoin = self.following.rejoin.as_ref().ok_or("the session isn't one a window can join")?;
        self.following.others += 1;
        let mut who = like.who().clone();
        who.author.device.0 = who.author.device.0.wrapping_add(OTHERS_FROM + self.following.others);
        let reads = self.following.windows.first().map_or(Reads::Apart, |(_, reads)| *reads);
        let peer = who.author.peer();
        let (carrier, invite) = rejoin(peer)?;
        let copy = reads.empty(peer);
        let mut studio = crate::studio::Studio::new(
            who,
            crate::studio::Parts {
                project: copy.project,
                shared: copy.shared,
                carrier,
                invite,
                transport: self.engine.played(),
            },
            now_ms,
        );
        studio.signed_in.clone_from(&like.signed_in);
        studio.set_recorder(self.engine.clone());
        let studio = Rc::new(RefCell::new(studio));
        self.add_window(studio.clone(), reads);
        Ok(studio)
    }

    /// `studio`'s window is shut: it follows the engine nowhere any more.
    pub fn remove_window(&mut self, studio: &Rc<RefCell<crate::studio::Studio>>) {
        self.following.windows.retain(|(each, _)| !Rc::ptr_eq(each, studio));
    }

    /// Whether the windows have followed the engine to another session
    /// since they joined.
    pub fn rejoined(&self) -> bool {
        self.following.rejoins > 0
    }

    /// The setlists open, and the one shown.
    pub fn sets(&self) -> &crate::sets::Sets {
        &self.sets
    }

    /// Counted up whenever what the setlist bar shows changes (a song or
    /// setlist switched to, one opened or closed, a song's outline read).
    /// Both counts only grow, so their sum changes whenever either does.
    pub fn sets_revision(&self) -> u64 {
        self.following.revision + self.outlines.arrived() + self.shelf.arrived()
    }

    /// The setlists changed (edited on Home): what the bar shows of them is
    /// read again, and the song open is as its set has it.
    pub fn sets_edited(&mut self) {
        self.engine.set_edited();
        self.following.revision += 1;
    }

    /// Where the engine's playhead is, seconds.
    fn position(&self) -> f64 {
        use transport::Transport as _;
        f64::from(crate::screen::playhead_seconds(
            &self.engine.transport.state(),
            self.engine.transport.now(),
        ))
    }

    /// Do a setlist's `action` (`perform.*`) on the engine, as the bar, a
    /// key or the menu asks: opening one open already switches to it,
    /// loading its song from where it was left; closing the one shown
    /// shows the last other one open. The windows follow at once.
    ///
    /// # Errors
    ///
    /// No setlists' folder, or the performer's refusal (the words).
    pub fn perform(&mut self, action: PerformAction, now_ms: f64) -> Result<(), String> {
        self.perform_typed(action, now_ms).map_err(|why| why.to_string())
    }

    /// [`Hub::perform`], its refusal typed: the set's own, or not served
    /// when there are no setlists to play.
    pub fn perform_typed(&mut self, action: PerformAction, now_ms: f64) -> Result<(), actions::Refusal> {
        use setlist::SetPerformer as _;
        let not_here = || {
            actions::Refusal::Action(actions::ActionError::NotServed {
                name: actions::Action::Perform(action.clone()).name().to_string(),
            })
        };
        // Studio a remote: the outside player moves, the setlist as it's heard to.
        if let Some(sent) = self.engine.remote_perform(&action) {
            return sent;
        }
        let performer = self.engine.performer().ok_or_else(not_here)?;
        let started = std::time::Instant::now();
        self.sets.leave(self.position());
        let seek = match self.sets.before(action.clone()) {
            crate::sets::Before::Perform(step) => {
                crate::sets::perform(&step, &action, |step| self.engine.perform(step)).map_err(actions::Refusal::Perform)?;
                let action = step;
                self.sets.after(&action, performer.performance().as_ref())
            }
            crate::sets::Before::CloseThenOpen(open) => {
                self.engine
                    .perform(PerformAction::CloseSetlist)
                    .map_err(actions::Refusal::Perform)?;
                self.sets.after(&PerformAction::CloseSetlist, None);
                crate::sets::perform(&open, &action, |step| self.engine.perform(step)).map_err(actions::Refusal::Perform)?;
                self.sets.after(&open, performer.performance().as_ref())
            }
        };
        if let Some(seconds) = crate::sets::put_at(&action, seek) {
            use transport::Transport as _;
            if let Err(why) = self.engine.transport.execute(transport::TransportAction::Seek { seconds }) {
                tracing::warn!(error = %why, "the song wasn't put back where it was left");
            }
        }
        self.following.revision += 1;
        self.follow(now_ms);
        tracing::info!(action = ?action, ms = started.elapsed().as_secs_f64() * 1e3, "setlist: performed and followed");
        Ok(())
    }

    /// [`Hub::perform_typed`] apart from the window's frames: the engine's
    /// switch (a song not made ready ahead opens its session) on a thread
    /// of its own, the load laid over the windows past the splash's
    /// threshold, the sets and the windows following once it's done
    /// ([`Hub::step_opening`], which says a refusal then).
    ///
    /// # Errors
    ///
    /// Not served here (no setlists), or something is opening already.
    pub fn perform_apart(&mut self, action: PerformAction, now_ms: f64) -> Result<(), actions::Refusal> {
        self.perform_apart_then(action, now_ms, Box::new(|_, _| Ok(())))
    }

    /// [`Hub::perform_apart`], then `after` on the window's thread once it
    /// is done and followed (a set opened, then played). Not when refused.
    ///
    /// # Errors
    ///
    /// As [`Hub::perform_apart`]'s, and `after`'s when it was done at once.
    pub fn perform_apart_then(&mut self, action: PerformAction, now_ms: f64, after: crate::opening::Then) -> Result<(), actions::Refusal> {
        let not_here = || {
            actions::Refusal::Action(actions::ActionError::NotServed {
                name: actions::Action::Perform(action.clone()).name().to_string(),
            })
        };
        let failed = |why| {
            actions::Refusal::Action(actions::ActionError::BadArguments {
                name: "perform".into(),
                why,
            })
        };
        if let Some(sent) = self.engine.remote_perform(&action) {
            return sent.and_then(|()| after(self, now_ms).map_err(failed));
        }
        self.engine.performer().ok_or_else(not_here)?;
        if self.opening.is_some() {
            self.perform_typed(action, now_ms)?;
            return after(self, now_ms).map_err(failed);
        }
        self.sets.leave(self.position());
        let steps = match self.sets.before(action.clone()) {
            crate::sets::Before::Perform(action) => vec![action],
            crate::sets::Before::CloseThenOpen(open) => vec![PerformAction::CloseSetlist, open],
        };
        let (handing, coming) = self.handing(false);
        let work = {
            let (steps, asked, host) = (steps.clone(), action.clone(), self.host.clone());
            move |engine: &Arc<Engine>| {
                let opened = engine.with_windows(handing(engine), || {
                    steps
                        .iter()
                        .try_for_each(|step| crate::sets::perform(step, &asked, |step| engine.perform(step)).map_err(|why| why.to_string()))
                });
                // Another part of the song open, say: nothing was handed over.
                host.announce();
                opened
            }
        };
        let then: crate::opening::Then = Box::new(move |hub: &mut Hub, now_ms: f64| {
            use setlist::SetPerformer as _;
            let performance = hub.engine.performer().and_then(|performer| performer.performance());
            let last = steps.len().saturating_sub(1);
            let mut seek = None;
            for (n, step) in steps.iter().enumerate() {
                seek = hub.sets.after(step, if n == last { performance.as_ref() } else { None });
            }
            if let Some(seconds) = crate::sets::put_at(&action, seek) {
                use transport::Transport as _;
                if let Err(why) = hub.engine.transport.execute(transport::TransportAction::Seek { seconds }) {
                    tracing::warn!(error = %why, "the song wasn't put back where it was left");
                }
            }
            hub.following.revision += 1;
            hub.follow(now_ms);
            tracing::info!(action = ?action, "setlist: performed apart and followed");
            after(hub, now_ms)
        });
        // The song's name is the engine's to say once it reaches its folder.
        let (name, opening) = ("the next song", loading::Opening::SetlistSong);
        let opening = crate::opening::InWindow::start(&self.engine, name, opening, work, Some(coming), then);
        self.opening = Some(opening.map_err(failed)?);
        Ok(())
    }

    /// When the engine has opened another session (a song switched to,
    /// by the bar, a key, MCP or a hand-over; another folder opened), every
    /// window drops its copy of the old one and takes a carrier of its own
    /// into the session and the copy made for it ([`Hub::open_song`]), or
    /// an empty one, which the engine fills: two
    /// songs' documents are never merged. Called first in each frame,
    /// before any window takes in what arrived. Whether they followed.
    #[tracing::instrument(skip_all, name = "hub.follow")]
    pub fn follow(&mut self, now_ms: f64) -> bool {
        crate::machines::waits(self.waiting());
        use setlist::SetPerformer as _;
        // Not into a session the engine is still opening.
        if self.engine_is_opening() {
            return false;
        }
        self.begin_again_if_refused(now_ms);
        let performance = self.engine.performer().and_then(|performer| performer.performance());
        let song = performance.as_ref().map(|p| (p.setlist.clone(), p.current));
        let now = Opened {
            document: self.engine.session_document(),
            song,
        };
        let was = self.following.session.replace(now.clone());
        let had_joined = self.following.has_joined;
        self.following.has_joined |= self.engine.has_joined();
        if was.as_ref() == Some(&now) {
            return false;
        }
        let Some(was) = was else {
            self.name_document(now.document.1);
            return false;
        };
        // Another song of the same session (a part of the show): a seek, no
        // document replaced, nothing for the windows to follow.
        let replaced = was.document.0 != now.document.0;
        if !replaced && was.document.1 != now.document.1 {
            // The same one, a blank session's until something was in it.
            self.name_document(now.document.1);
        }
        // Switched to by someone else (MCP, a hand-over): the sets follow too.
        // (By this window, they do once the engine is done.)
        if let Some(performance) = performance.as_ref().filter(|_| !self.engine_is_working())
            && (self.sets.shown.as_ref() != Some(&performance.setlist)
                || self.sets.shown().and_then(|open| open.current) != Some(performance.current))
        {
            self.sets.after(
                &PerformAction::GoToSong {
                    entry: performance.current,
                },
                Some(performance),
            );
            self.following.revision += 1;
        }
        if !replaced {
            return false;
        }
        // The same song, filled again for what the windows were sent: what
        // was done in one and never got to the engine goes with its copy.
        let is_the_same = now.document.1.is_some() && was.document.1 == now.document.1;
        if is_the_same && !self.engine.is_a_copy() && !self.may_fill_again(now_ms) {
            // Looked at again next frame.
            self.following.session = Some(was);
            return false;
        }
        // Another one, or theirs opened anew: what was done in a window
        // while the line was down goes with its copy too.
        if !is_the_same && had_joined && !self.keeps_what_is_lost(now_ms) {
            self.following.session = Some(was);
            return false;
        }
        self.following.undone_ms = None;
        let Some(rejoin) = &self.following.rejoin else { return false };
        self.following.rejoins += 1;
        let fresh_carrier = |peer: u64| peer ^ (self.following.rejoins << 48);
        let mut followed = true;
        let document = now.document.1;
        // Made for this song: what's left of another's is for nobody.
        let mut copies = self.following.copies.take().filter(|copies| copies.document == now.document);
        for (studio, reads) in &self.following.windows {
            let Ok(mut studio) = studio.try_borrow_mut() else {
                followed = false;
                continue;
            };
            let peer = studio.who().author.peer();
            let made = copies.as_mut().and_then(|copies| copies.of.remove(&peer));
            let fresh = made.unwrap_or_else(|| reads.empty(peer));
            tracing::debug!(carrier = fresh_carrier(peer), "a window rejoins the session");
            match rejoin(fresh_carrier(peer)) {
                Ok((carrier, invite)) => {
                    studio.follow_session(
                        crate::studio::Parts {
                            project: fresh.project,
                            shared: fresh.shared,
                            carrier,
                            invite,
                            transport: self.engine.played(),
                        },
                        now_ms,
                    );
                    // The new song's: a copy still on the last one is never taken in.
                    studio.set_document(document);
                }
                Err(why) => {
                    tracing::warn!(error = %why, "a window couldn't rejoin the session");
                    followed = false;
                }
            }
        }
        if followed {
            // Their new copies count on from the same place.
            self.following.kept.clear();
            self.following.has_joined = self.engine.has_joined();
        } else {
            // Tried again next frame, with the copies not taken yet.
            self.following.session = Some(was);
            self.following.copies = copies;
        }
        // Whatever the engine had announced was for the old copies.
        self.announce();
        followed
    }

    /// The computer whose song this is refuses what's here: it's kept beside
    /// and the song fetched again, which the windows follow. Tried again now
    /// and then when it can't be kept: until then nothing is let go of.
    fn begin_again_if_refused(&mut self, now_ms: f64) {
        let which = self.engine.session_document().0;
        if self.following.session.as_ref().is_some_and(|was| was.document.0 != which) {
            // The windows are on their way to a new copy already.
            return;
        }
        let mut windows = self.following.windows.iter();
        let is_refused = windows.any(|(studio, _)| studio.try_borrow().is_ok_and(|studio| studio.is_refused()));
        if !is_refused && !self.engine.is_refused_there() {
            return;
        }
        if self
            .following
            .refused_ms
            .is_some_and(|at| (0.0..REFUSED_AGAIN_MS).contains(&(now_ms - at)))
        {
            return;
        }
        self.following.refused_ms = Some(now_ms);
        // All of them: one that wasn't told yet is filled again as well.
        match self.engine.begin_again(|| self.held_in_windows()) {
            Ok(()) => self.following.refused_ms = None,
            Err(why) => {
                tracing::error!(%why, "what the other computer refused couldn't be kept here");
                self.engine.tell(format!(
                    "{}, so it isn't taken there. It couldn't be kept here either: {why}. Save it somewhere before you leave the song.",
                    studio_engine::NOT_OF_THE_SONG
                ));
            }
        }
    }

    /// Whether the windows can take the song from the engine again: what was
    /// done in each is in it, or kept beside. It may be on its way there yet,
    /// behind what the engine is looking at: it's given a while.
    fn may_fill_again(&mut self, now_ms: f64) -> bool {
        let mut undone = Vec::new();
        for (studio, _) in &self.following.windows {
            let Ok(studio) = studio.try_borrow() else { return false };
            let (author, version) = (studio.who().author.peer(), studio.version());
            if !self.engine.has_all_by(author, &version) && !self.following.kept.contains(&(author, version.clone())) {
                undone.push((author, version));
            }
        }
        if undone.is_empty() {
            return true;
        }
        let is_within = |since: f64, ms: f64| (0.0..ms).contains(&(now_ms - since));
        let since = *self.following.undone_ms.get_or_insert(now_ms);
        if is_within(since, ON_ITS_WAY_MS) || self.following.refused_ms.is_some_and(|at| is_within(at, REFUSED_AGAIN_MS)) {
            return false;
        }
        match self.engine.keep_undone(self.held_in_windows()) {
            Ok(()) => {
                self.following.refused_ms = None;
                self.following.kept = undone;
                true
            }
            Err(why) => {
                tracing::error!(%why, "what was done in a window couldn't be kept");
                self.following.refused_ms = Some(now_ms);
                self.engine
                    .tell(format!("{}. It couldn't be kept beside it: {why}.", studio_engine::NOT_IN_THE_SONG));
                false
            }
        }
    }

    /// How many steps made in the windows here wait for the computer whose
    /// session this is.
    pub fn waiting(&self) -> u32 {
        let windows = self.following.windows.iter();
        windows.filter_map(|(studio, _)| Some(studio.try_borrow().ok()?.waiting())).sum()
    }

    /// Whether what was done in a window and may never have got to the
    /// computer whose session this was is kept, if there is any.
    fn keeps_what_is_lost(&mut self, now_ms: f64) -> bool {
        let windows = self.following.windows.iter();
        let lost: Vec<_> = windows
            .filter_map(|(studio, _)| studio.try_borrow().ok().filter(|studio| studio.is_lost())?.held())
            .collect();
        if lost.is_empty() {
            return true;
        }
        let again = self
            .following
            .refused_ms
            .is_some_and(|at| (0.0..REFUSED_AGAIN_MS).contains(&(now_ms - at)));
        if again {
            return false;
        }
        match self.engine.keep_lost(lost) {
            Ok(()) => {
                self.following.refused_ms = None;
                true
            }
            Err(why) => {
                tracing::error!(%why, "what was done in a window last couldn't be kept");
                self.following.refused_ms = Some(now_ms);
                self.engine.tell(format!(
                    "{}. It couldn't be kept here either: {why}. Save it somewhere.",
                    studio_engine::NOT_THERE_IN_TIME
                ));
                false
            }
        }
    }

    /// What every window has, each with its author.
    fn held_in_windows(&self) -> Vec<(u64, sync::Update)> {
        let windows = self.following.windows.iter();
        windows.filter_map(|(studio, _)| studio.try_borrow().ok()?.held()).collect()
    }

    /// Every window's copy is of `document`: what it sends from now on is
    /// tagged with it, so nothing of it is taken for the next song's.
    fn name_document(&self, document: Option<u64>) {
        for (studio, _) in &self.following.windows {
            if let Ok(studio) = studio.try_borrow() {
                studio.set_document(document);
            }
        }
    }

    /// What the setlist bar shows: the setlist shown, its songs, and each
    /// song's outline (its session's regions, read once a folder).
    #[tracing::instrument(skip_all, name = "hub.bar")]
    pub fn bar(&mut self) -> Option<(setlist_bar::model::Set, BTreeMap<EntryId, setlist_bar::model::Outline>)> {
        use setlist::SetPerformer as _;
        let shown = self.sets.shown.clone()?;
        let store = self.engine.setlist_store()?;
        let shelved = self.shelf.read(&store, self.following.revision, Some(&shown))?;
        let resolved = shelved.resolved.as_ref().filter(|resolved| resolved.setlist.id == shown)?;
        let performance = self.engine.performer().and_then(|performer| performer.performance());
        let set = setlist_bar::model::Set::of(resolved, &shelved.library, performance.as_ref());
        let mut outlines = BTreeMap::new();
        let mut unread = Vec::new();
        for (entry, available) in resolved.setlist.entries.iter().zip(&resolved.availability) {
            let setlist::Availability::Here { folder, .. } = available else {
                continue;
            };
            // A part of a show is cut to its part by the bar (`Song::part`).
            match self.outlines.get(folder) {
                Some(Some(outline)) => {
                    outlines.insert(entry.id, outline);
                }
                Some(None) => {}
                None => unread.push(folder.clone()),
            }
        }
        self.outlines.read_apart(unread);
        Some((set, outlines))
    }

    /// Every setlist in the library, for the switcher: its id, name, and
    /// whether it's open here and shown.
    #[tracing::instrument(skip_all, name = "hub.listed")]
    pub fn listed(&self) -> Vec<setlist_bar::model::Listed> {
        let Some(store) = self.engine.setlist_store() else {
            return Vec::new();
        };
        let Some(shelved) = self.shelf.read(&store, self.following.revision, self.sets.shown.as_ref()) else {
            return Vec::new();
        };
        let mut listed: Vec<setlist_bar::model::Listed> = shelved
            .setlists
            .setlists()
            .map(|setlist| setlist_bar::model::Listed {
                id: setlist.id.clone(),
                name: setlist.name.clone(),
                open: self.sets.open.iter().any(|open| open.id == setlist.id),
                shown: self.sets.shown.as_ref() == Some(&setlist.id),
            })
            .collect();
        listed.sort_by_key(|window| (!window.open, window.name.to_lowercase()));
        listed
    }

    /// Start Signal Live as `plan` says when it's first asked for (instead
    /// of the defaults: the starter profile's name, the setup's input).
    pub fn plan_signal_live(&mut self, plan: crate::signal_live::Plan) {
        self.signal_live = crate::signal_live::Rig::planned(plan);
    }

    /// Signal Live when it's playing already: asking never starts it (Home's
    /// switches show the rig that plays, else the profile unplugged).
    pub fn signal_live_playing(&self) -> Option<crate::signal_live::Started> {
        self.signal_live.playing(&self.engine)
    }

    /// A page of a rig put up, till what's given back is dropped.
    pub fn signal_page_up(&self) -> crate::signal_live::PageUp {
        self.signal_live.page_up()
    }

    /// The rig playing with none of its pages up.
    pub fn signal_live_unseen(&self) -> Option<crate::signal_live::Started> {
        self.signal_live.unseen(&self.engine)
    }

    /// Signal's Load: the rig on this engine, started now if it isn't
    /// playing. Nothing else starts it.
    ///
    /// # Errors
    ///
    /// Why it didn't start (tried again on the next press).
    pub fn load_signal_live(&mut self) -> Result<crate::signal_live::Started, String> {
        self.signal_live.load(&self.engine)
    }

    /// Signal's Unload: the rig off this engine, back to a controller.
    ///
    /// # Errors
    ///
    /// The project refused the rig track's removal.
    pub fn unload_signal_live(&mut self) -> Result<(), String> {
        self.signal_live.unload(&self.engine)
    }

    /// The rig's planned profile and why its last Load failed, for
    /// Signal shown as a controller; never starts it.
    pub fn signal_live_unplugged(&self) -> (signal_performance::Profile, Option<String>) {
        (self.signal_live.unplugged_profile(), self.signal_live.failed())
    }

    /// Signal Live on `track`, whose Signal fx holds a profile already;
    /// none when it holds no rig the engine has made.
    pub fn signal_live_on(&mut self, track: track::TrackId) -> Option<crate::signal_live::Started> {
        self.signal_live.on_track(&self.engine, track)
    }

    /// Take in what arrives for the engine on a thread of its own from now
    /// on, at `now_ms`'s time, not in the window's frames: a change taken
    /// in makes the engine read the whole project and describe its graph
    /// again (hundreds of milliseconds on a big session), which a frame
    /// can't wait for. [`Hub::receive`] then only looks. For a window on a
    /// real clock; a scripted one (a bench, a showcase) keeps receiving in
    /// its frames, on its own time.
    pub fn receive_apart(&mut self, now_ms: fn() -> f64) {
        if self.apart.is_some() {
            return;
        }
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let folder = Arc::new(std::sync::Mutex::new(self.engine.session_folder()));
        let (engine, host, stopping, folder_now) = (self.engine.clone(), self.host.clone(), stop.clone(), folder.clone());
        let thread = std::thread::Builder::new()
            .name("engine-receive".into())
            .spawn(move || {
                let mut beat = f64::NEG_INFINITY;
                while !stopping.load(std::sync::atomic::Ordering::Acquire) {
                    let now = now_ms();
                    host.announce();
                    host.receive(now);
                    if now - beat >= HEARTBEAT_EVERY_MS {
                        beat = now;
                        host.heartbeat(now);
                    }
                    // The folder, looked up here: the session's lock is held
                    // while a change is read, and a frame mustn't wait for it.
                    *folder_now.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = engine.session_folder();
                    std::thread::park_timeout(APART_EVERY);
                }
            })
            .ok();
        self.apart = thread.map(|thread| Apart {
            stop,
            folder,
            thread: Some(thread),
        });
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    /// Send what the engine was told since the last look, then take in what
    /// arrived and answer what's asked.
    /// Nothing while the engine receives apart: its thread does it.
    pub fn receive(&mut self, now_ms: f64) -> Arrived {
        if self.apart.is_some() {
            return Arrived::default();
        }
        self.host.announce();
        self.host.receive(now_ms)
    }

    /// Everyone gets what the engine's document gained that they weren't
    /// sent: an edit through the command line, HTTP or MCP, a folder opened.
    /// Its own thread does it while it receives apart.
    pub fn announce(&self) {
        if self.apart.is_none() {
            self.host.announce();
        }
    }

    /// Now and then: say what the engine has, so anyone missing something
    /// gets it, and forget whoever has gone quiet. Its own thread does it
    /// while it receives apart.
    pub fn heartbeat(&mut self, now_ms: f64) {
        if self.apart.is_none() {
            self.host.heartbeat(now_ms);
        }
    }

    /// The engine's session folder, if one is open: as its thread last saw
    /// it while it receives apart (never waiting on the session's lock).
    pub fn session_folder(&self) -> Option<std::path::PathBuf> {
        match &self.apart {
            Some(apart) => apart.folder.lock().unwrap_or_else(std::sync::PoisonError::into_inner).clone(),
            None => self.engine.session_folder(),
        }
    }

    /// Render `speed` seconds for each second of the clock from now on
    /// (offline only): a showcase records four passes in a second's clip.
    pub fn set_speed(&mut self, speed: f64) {
        self.speed = speed.max(0.0);
    }

    /// Frames the hub has sent, ever.
    pub fn sent(&self) -> u64 {
        self.host.sent()
    }

    /// An engine with no sound card renders only when asked. So that time
    /// passes for it as for a sound card (the playhead moves, the meters
    /// read), render what the clock says is due, at `now_ms`. Nothing for
    /// an engine on a sound card, or the first time.
    pub fn keep_time(&mut self, now_ms: f64) {
        if self.engine.config.output != Output::Offline {
            return;
        }
        let Some(last) = self.kept.replace(now_ms) else { return };
        // The engine opening a set holds its set playback: a render would
        // wait for it here, in the window's frame.
        if self.engine_is_working() {
            return;
        }
        let seconds = ((now_ms - last) / 1_000.0 * self.speed).clamp(0.0, MOST_SECONDS * self.speed.max(1.0));
        self.owed += seconds * f64::from(self.engine.config.rate.hz());
        let frames = self.owed.floor();
        self.owed -= frames;
        if frames >= 1.0
            && let Err(why) = self.engine.render_into(frames as u64, &mut self.rendered)
        {
            tracing::warn!(error = %why, "the offline engine didn't render");
        }
    }
}

/// A song's outline from the session text in `folder` (the first
/// `.session` there), read as the session would open it; None when there's
/// none, it doesn't read, or it has no regions.
/// Each song's outline, by its session folder, read on a thread of its
/// own: a song's outline is its whole session imported, and a recital's 18
/// sessions (35 MB of text) read in the bar's first frame held the
/// window's thread for 11 s at launch (Voyager, 2026-12-07). The bar shows
/// each song's outline when it arrives ([`Hub::sets_revision`]).
/// The setlist files as last read, for the bar and the switcher: read on
/// a thread of its own whenever the setlists change, never on the
/// window's (each read is every song and setlist file in the library,
/// seconds on a network or FUSE drive).
#[derive(Default)]
struct Shelf {
    /// The last read, and the asking it answered.
    read: std::cell::RefCell<Option<(Asking, Arc<Shelved>)>>,
    /// A read under way, and what it was asked for.
    reading: std::cell::RefCell<Option<(Asking, std::sync::mpsc::Receiver<Shelved>)>>,
    /// How many reads have arrived: the windows follow each.
    arrived: std::cell::Cell<u64>,
}

/// What a read of the shelf answers: the setlists as of `revision`, and
/// the set `shown` resolved.
type Asking = (u64, Option<SetlistId>);

/// The setlists, the library, and the set shown resolved, as read.
struct Shelved {
    setlists: setlist::Setlists,
    library: song::Library,
    resolved: Option<setlist::Resolved>,
}

impl Shelf {
    /// The last read (it may be older than `revision`), a new one started
    /// on a thread when it is and none is under way. `None` before the
    /// first read arrives.
    fn read(&self, store: &setlist::SetlistStoreRef, revision: u64, shown: Option<&SetlistId>) -> Option<Arc<Shelved>> {
        let asking: Asking = (revision, shown.cloned());
        self.take_in();
        let fresh = self.read.borrow().as_ref().is_some_and(|(asked, _)| *asked == asking);
        if !fresh && self.reading.borrow().is_none() {
            let (tell, told) = std::sync::mpsc::channel();
            let (store, shown) = (store.clone(), asking.1.clone());
            let started = std::thread::Builder::new().name("setlist-shelf".into()).spawn(move || {
                let shelved = shelve(&store, shown);
                // The window may have closed: nobody to tell is fine.
                let _ = tell.send(shelved);
            });
            // No thread: the last read stands, asked for again next frame.
            if started.is_ok() {
                *self.reading.borrow_mut() = Some((asking, told));
            }
        }
        self.read.borrow().as_ref().map(|(_, shelved)| shelved.clone())
    }

    /// The read under way, taken in if it's done.
    fn take_in(&self) {
        let arrived = self
            .reading
            .borrow()
            .as_ref()
            .and_then(|(asked, told)| told.try_recv().ok().map(|shelved| (asked.clone(), shelved)));
        if let Some((asked, shelved)) = arrived {
            *self.reading.borrow_mut() = None;
            *self.read.borrow_mut() = Some((asked, Arc::new(shelved)));
            self.arrived.set(self.arrived.get() + 1);
        }
    }

    /// How many reads have arrived, one just done among them: the windows
    /// ask for the shelf again only when this moves, so a read nobody else
    /// prompts (Ignition opened on its last set) is seen here or never.
    fn arrived(&self) -> u64 {
        self.take_in();
        self.arrived.get()
    }
}

/// The setlist files read: every setlist, the library, `shown` resolved.
#[tracing::instrument(skip_all, name = "setlists.shelve")]
fn shelve(store: &setlist::SetlistStoreRef, shown: Option<SetlistId>) -> Shelved {
    use setlist::SetlistStore as _;
    Shelved {
        setlists: store.setlists(),
        library: store.library(),
        resolved: shown.and_then(|id| store.resolve(id).ok()),
    }
}

#[derive(Default)]
struct Outlines {
    read: Arc<std::sync::Mutex<BTreeMap<String, Option<setlist_bar::model::Outline>>>>,
    /// Folders given to a reading thread, read or not yet.
    asked: std::collections::BTreeSet<String>,
    /// How many have been read.
    arrived: Arc<std::sync::atomic::AtomicU64>,
}

impl Outlines {
    /// `folder`'s outline: read (none: it has none), or not read yet.
    fn get(&self, folder: &str) -> Option<Option<setlist_bar::model::Outline>> {
        self.read
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(folder)
            .cloned()
    }

    fn arrived(&self) -> u64 {
        self.arrived.load(std::sync::atomic::Ordering::Acquire)
    }

    /// Read those of `folders` not asked for yet, in order, on a thread.
    fn read_apart(&mut self, folders: Vec<String>) {
        let folders: Vec<String> = folders.into_iter().filter(|folder| self.asked.insert(folder.clone())).collect();
        if folders.is_empty() {
            return;
        }
        let (read, arrived) = (self.read.clone(), self.arrived.clone());
        let spawned = std::thread::Builder::new().name("setlist-outlines".into()).spawn(move || {
            for folder in folders {
                let outline = outline_of(std::path::Path::new(&folder));
                read.lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .insert(folder, outline);
                arrived.fetch_add(1, std::sync::atomic::Ordering::Release);
            }
        });
        if let Err(why) = spawned {
            tracing::warn!(error = %why, "the setlist's outlines weren't read");
        }
    }
}

fn outline_of(folder: &std::path::Path) -> Option<setlist_bar::model::Outline> {
    let text = session_text::light_show::read_whole(&studio_engine::song_file(folder)).ok()?;
    let actions = session_text::import(&text, &project::ProjectState::default()).ok()?;
    let project = project::ProjectState::default().apply_all(&actions).ok()?;
    setlist_bar::model::outline(&project)
}

/// The engine's receiving thread, stopped when the hub goes.
struct Apart {
    stop: Arc<std::sync::atomic::AtomicBool>,
    /// The session folder, as the thread last saw it.
    folder: Arc<std::sync::Mutex<Option<std::path::PathBuf>>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for Apart {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod shelf_tests {
    use std::time::{Duration, Instant};

    /// The windows look at `arrived` each frame and at the shelf only when
    /// it moves: Ignition opened on its last set had one song tab and a
    /// dead Next until something else changed.
    #[test]
    fn a_read_nobody_prompts_is_told_when_it_is_done() {
        let folder = tempfile::tempdir().expect("a folder");
        let store: setlist::SetlistStoreRef = std::sync::Arc::new(studio_assembly::setlist_store(
            folder.path().join("Songs"),
            folder.path().join("Setlists"),
        ));
        let shelf = super::Shelf::default();
        assert!(shelf.read(&store, 1, None).is_none(), "asked for, not read yet");
        let until = Instant::now() + Duration::from_secs(20);
        while shelf.arrived() == 0 {
            assert!(Instant::now() < until, "the read is never told");
            std::thread::yield_now();
        }
        assert!(shelf.read(&store, 1, None).is_some());
    }
}
