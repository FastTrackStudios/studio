//! Each song's window as it was left on this computer, put back when the
//! song is opened again: the zoom and the scroll both ways, the folders
//! open, the lanes and takes shown, the selected track, the panels (the
//! mixer and its height), the effects' windows and whether the metronome
//! clicks. What is kept and how it's read is [`song_view`]'s; this is when,
//! and the file.
//!
//! The first window looks once a frame ([`follow`]), after it followed the
//! engine to a song and before that song's view is fitted
//! ([`crate::song_views`]):
//!
//! | The song | What's done |
//! |---|---|
//! | just came | its file is read; the last song's view is written |
//! | is still arriving | nothing, or its view would be written over half read |
//! | is here | the view is put back, once |
//! | looks another way than was noted | that's noted, and written once it rests |
//! | is in a window of another size | panels put back and not moved since fit it |
//!
//! A song in a set isn't kept: a show's songs each open whole.
//!
//! Files are this computer's (its state folder, `Session/Views`), written
//! on a thread of their own and as the app ends. One that can't be read or
//! written is no view, never an error: the song opens as it always did.

use std::{
    cell::RefCell,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, Weak, mpsc},
    time::{Duration, Instant},
};

use song_view::{Arrangement, ByHand, Panels, SongView};
use studio_engine::Engine;
use sync::SharedDocument as _;
use transport::Transport as _;

use crate::screen::Screen;
use crate::studio::Studio;

/// How long a view rests before it's written, and how long it's written
/// late at most while it never does (the arrangement follows the playhead).
const RESTS: Duration = Duration::from_secs(2);
const AT_LATEST: Duration = Duration::from_secs(20);

/// How long a song may take to arrive in the window, ms, before its view
/// is given up and noted afresh.
const ARRIVES_WITHIN_MS: f64 = 60_000.0;

/// A song's view to be written.
#[derive(Debug, Clone)]
struct Note {
    /// Which of the engine's songs it is (`Engine::session_document`).
    place: u64,
    /// Its file; none for a song with no folder yet.
    file: Option<PathBuf>,
    view: SongView,
}

#[derive(Debug, Default)]
struct Notes {
    now: Option<Note>,
    /// Views of songs left, not written yet.
    left: Vec<Note>,
}

/// The files, shared with the thread that writes them.
struct Files {
    folder: PathBuf,
    engine: Weak<Engine>,
    notes: Mutex<Notes>,
    writing: Mutex<()>,
}

/// The song in the window.
struct Shown {
    /// Which of the window's songs (`Studio::song`), and of the engine's.
    song: u64,
    place: u64,
    file: Option<PathBuf>,
    /// Its view, while it isn't put back.
    waiting: Option<Waiting>,
    noted: Option<Noted>,
    /// Its panels as they were last seen, here or the last time.
    panels: Option<Panels>,
}

struct Waiting {
    view: SongView,
    /// The first frame it was waited on, ms.
    since: Option<f64>,
    /// The arrangement is, the panels aren't built yet.
    arranged: bool,
}

/// What was noted last, to see a change by.
struct Noted {
    arrangement: Arrangement,
    layout: Option<NotedLayout>,
    click: Option<bool>,
}

/// The screen shown and its layout, the effects pinned and what a hand did
/// to their windows.
#[derive(Clone)]
struct NotedLayout {
    screen: String,
    layout: dock_model::dockspace::Dockspace,
    pinned: Vec<u64>,
    by_hand: ByHand,
}

/// The window whose songs' views are kept: the app's first.
struct Window {
    studio: Rc<RefCell<Studio>>,
    files: Arc<Files>,
    wake: mpsc::SyncSender<()>,
    shown: Option<Shown>,
}

thread_local! {
    // layout:allow(static) the one window of this thread whose songs' views are kept, looked for by its frames
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

// layout:allow(static) the app ends on another thread than the window's
static ENDING: Mutex<Option<Arc<Files>>> = Mutex::new(None);

/// This computer's folder of views, if it names one.
pub(crate) fn folder() -> Option<PathBuf> {
    Some(dirs::state_dir().or_else(dirs::data_local_dir)?.join("Session/Views"))
}

/// Keep how songs look in `studio`'s window from now on, in `folder`.
/// `here`: the window opens on a song already read, whose view is put back
/// before its first frame, and the playhead where it was.
pub(crate) fn keep(engine: &Arc<Engine>, studio: &Rc<RefCell<Studio>>, folder: PathBuf, here: bool) {
    let (wake, woken) = mpsc::sync_channel(1);
    let files = Arc::new(Files {
        folder,
        engine: Arc::downgrade(engine),
        notes: Mutex::default(),
        writing: Mutex::new(()),
    });
    *ENDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(files.clone());
    let writer = Arc::downgrade(&files);
    // No thread, no views written but at the end.
    let _ = std::thread::Builder::new().name("song views".into()).spawn(move || {
        while woken.recv().is_ok() {
            let first = Instant::now();
            while first.elapsed() < AT_LATEST && woken.recv_timeout(RESTS).is_ok() {}
            let Some(files) = writer.upgrade() else { break };
            files.write();
        }
    });
    let mut window = Window {
        studio: studio.clone(),
        files,
        wake,
        shown: None,
    };
    if here {
        window.opened_on(engine);
    }
    WINDOW.with(|slot| *slot.borrow_mut() = Some(window));
}

/// A frame of `screen`'s: its song's view put back, or noted if it changed.
pub(crate) fn follow(screen: &Screen, now: f64) {
    WINDOW.with(|slot| {
        if let Some(window) = slot.borrow_mut().as_mut()
            && Rc::ptr_eq(&window.studio, screen.studio())
        {
            window.follow(screen, now);
        }
    });
}

/// The app ends: what isn't written yet is.
pub(crate) fn finish() {
    let files = ENDING.lock().unwrap_or_else(PoisonError::into_inner).take();
    if let Some(files) = files {
        files.write();
    }
}

/// The app of this thread ends: a test's.
#[cfg(test)]
pub(crate) fn finish_here() {
    let window = WINDOW.with(|slot| slot.borrow_mut().take());
    window.expect("views are kept").files.write();
}

impl Window {
    /// The song the app opened on, before the window is drawn.
    fn opened_on(&mut self, engine: &Engine) {
        self.come(engine);
        // Not read yet after all: once it is, as any other song's.
        let is_read = !self.studio.borrow().project().tracks.is_empty();
        if let Some(waiting) = self.shown.as_mut().and_then(|shown| shown.waiting.as_mut()).filter(|_| is_read)
            && is_held(engine, &waiting.view) == Some(true)
        {
            self.studio.borrow_mut().arrange_as(&waiting.view.arrangement);
            waiting.click(engine);
            waiting.arranged = true;
            if let Some(seconds) = waiting.view.seconds
                && !engine.transport.state().playing
            {
                // A place the transport won't go to: it stays at the start.
                let _ = engine.transport.execute(transport::TransportAction::Seek { seconds });
            }
        }
    }

    /// Another song is in the window: the last one's view is left to be
    /// written, this one's is read.
    fn come(&mut self, engine: &Engine) {
        self.files.leave();
        let _ = self.wake.try_send(()); // Full: awake already.
        let file = engine.session_folder().and_then(|folder| self.files.file_of(&folder));
        let waiting = file.as_deref().and_then(|file| self.files.read(file)).map(|view| Waiting {
            view,
            since: None,
            arranged: false,
        });
        self.shown = Some(Shown {
            song: self.studio.borrow().song(),
            place: engine.session_document().0,
            file,
            waiting,
            noted: None,
            panels: None,
        });
    }

    fn follow(&mut self, screen: &Screen, now: f64) {
        let Some(engine) = self.files.engine.upgrade() else { return };
        let song = self.studio.borrow().song();
        if self.shown.as_ref().is_none_or(|shown| shown.song != song) {
            screen.leave_panels();
            self.come(&engine);
        }
        let Some(shown) = self.shown.as_mut() else { return };
        // A set's song opens whole, and one not here yet has no look.
        if screen.in_a_set() || screen.is_empty() {
            return;
        }
        if let Some(waiting) = shown.waiting.as_mut() {
            let Some(done) = waiting.put_back(screen, &engine, now) else {
                return;
            };
            shown.panels = shown.waiting.take().and_then(|waiting| waiting.view.panels).filter(|_| done);
        }
        // Fitted to a smaller window they are kept as they were left.
        let left = screen.fit_again();
        let click = clicks(&engine, shown.place);
        let Some(noted) = noted(screen, click, shown.noted.as_ref()) else {
            return;
        };
        let studio = self.studio.borrow();
        if let Some(now) = &noted.layout
            && let Some(made) = screen.made(&now.screen)
        {
            let of = || {
                let mut panels = Panels::of(&now.screen, &made, &now.layout, &now.pinned)?;
                panels.by_hand = Some(now.by_hand.clone());
                Some(panels)
            };
            shown.panels = left.map_or_else(of, |left| Some((*left).clone()));
        }
        let mut view = SongView::new(studio.version().0, noted.arrangement.clone(), shown.panels.clone());
        view.click = noted.click;
        shown.noted = Some(noted);
        self.files.notes.lock().unwrap_or_else(PoisonError::into_inner).now = Some(Note {
            place: shown.place,
            file: shown.file.clone(),
            view,
        });
        let _ = self.wake.try_send(()); // Full: awake already.
    }
}

/// Whether the metronome clicks in the song at `place`; none once the
/// engine is at another.
fn clicks(engine: &Engine, place: u64) -> Option<bool> {
    let on = engine.transport.sent().metronome;
    // Asked last: it was still this song's.
    (engine.session_document().0 == place).then_some(on)
}

/// How `screen` looks, if that's another way than `before`. A screen that
/// isn't the song's (Home) says nothing of the panels: they stay as noted.
fn noted(screen: &Screen, click: Option<bool>, before: Option<&Noted>) -> Option<Noted> {
    let click = click.or_else(|| before.and_then(|before| before.click));
    let studio = screen.studio().borrow();
    let (timeline, met, by_hand) = (studio.timeline(), studio.folders_met(), screen.left_by_hand());
    let arranged = before.is_some_and(|before| before.arrangement.is_of(timeline, by_hand, met.len()));
    let layout = screen.with_layout(|name, layout, pinned| {
        let windows = screen.by_hand(layout);
        let same = |was: &&NotedLayout| was.screen == name && was.layout == *layout && was.pinned == pinned && was.by_hand == windows;
        let before = before.and_then(|before| before.layout.as_ref()).filter(same);
        before.is_none().then(|| NotedLayout {
            screen: name.to_owned(),
            layout: layout.clone(),
            pinned: pinned.to_vec(),
            by_hand: windows,
        })
    });
    let layout = layout.flatten();
    if arranged && layout.is_none() && before.is_some_and(|before| before.click == click) {
        return None;
    }
    Some(Noted {
        arrangement: Arrangement::of(timeline, by_hand, met.iter().copied()),
        layout: layout.or_else(|| before.and_then(|before| before.layout.clone())),
        click,
    })
}

/// Whether the engine's song holds what the one `view` is of held: not, it's
/// another song in the same place. None while the song is being changed.
fn is_held(engine: &Engine, view: &SongView) -> Option<bool> {
    match engine.has_version(&sync::Version(view.held.clone())) {
        std::task::Poll::Ready(is) => Some(is),
        std::task::Poll::Pending => None,
    }
}

impl Waiting {
    /// Put back on `screen` once the song is all there: whether it was, or
    /// is another song's; none while it has to wait.
    fn put_back(&mut self, screen: &Screen, engine: &Engine, now: f64) -> Option<bool> {
        if !is_held(engine, &self.view)? {
            return Some(false);
        }
        if !self.arranged {
            let studio = screen.studio();
            let here = studio.borrow().latest().current && studio.borrow().version() == engine.shared().version();
            if !here {
                let since = *self.since.get_or_insert(now);
                return (now - since > ARRIVES_WITHIN_MS).then_some(false);
            }
            studio.borrow_mut().arrange_as(&self.view.arrangement);
            self.click(engine);
            self.arranged = true;
        }
        screen.look_as(&self.view).then_some(true)
    }

    /// The metronome on or off, as it was in this song.
    fn click(&self, engine: &Engine) {
        if let Some(on) = self.view.click
            && engine.transport.sent().metronome != on
            && let Err(why) = engine.transport.execute(transport::TransportAction::SetMetronome { on })
        {
            tracing::debug!(%why, "the metronome isn't as it was in this song");
        }
    }
}

impl Files {
    fn file_of(&self, song: &Path) -> Option<PathBuf> {
        Some(self.folder.join(song_view::file_name(&song.canonicalize().ok()?)))
    }

    /// The view in `file`, or the one still to be written there.
    fn read(&self, file: &Path) -> Option<SongView> {
        let notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(note) = notes.left.iter().rev().find(|note| note.file.as_deref() == Some(file)) {
            return Some(note.view.clone());
        }
        drop(notes);
        let mut text = Vec::new();
        let most = song_view::AT_MOST as u64 + 1;
        std::io::Read::read_to_end(&mut std::io::Read::take(fs::File::open(file).ok()?, most), &mut text).ok()?;
        SongView::read(&text)
    }

    /// The song noted last is left: another comes.
    fn leave(&self) {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(note) = notes.now.take() {
            notes.left.push(note);
        }
    }

    /// Everything noted, written.
    fn write(&self) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let (left, now) = {
            let notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
            (notes.left.clone(), notes.now.clone())
        };
        for note in &left {
            self.write_one(note);
        }
        self.notes.lock().unwrap_or_else(PoisonError::into_inner).left.drain(..left.len());
        if let Some(note) = now {
            self.write_one(&self.as_open(note));
        }
    }

    /// `note` with what only the engine knows of the song while it's open:
    /// where it's played to, and its folder once it was saved, or saved as
    /// another.
    fn as_open(&self, mut note: Note) -> Note {
        let Some(engine) = self.engine.upgrade() else { return note };
        let state = engine.transport.state();
        let seconds = state.rate.seconds(state.position_at(engine.transport.now())).0;
        let file = engine.session_folder().and_then(|folder| self.file_of(&folder));
        // Asked last: still this song's, all of it.
        if engine.session_document().0 == note.place {
            note.view.seconds = Some(seconds.max(0.0));
            note.file = file.or(note.file);
        }
        note
    }

    fn write_one(&self, note: &Note) {
        let (Some(file), Some(text)) = (&note.file, note.view.text()) else {
            return;
        };
        if let Err(why) = write_whole(file, &text) {
            tracing::debug!(%why, "how a song looked wasn't kept");
        }
    }
}

/// `text` in `file`, all of it or as it was before: only this person's to
/// read.
fn write_whole(file: &Path, text: &[u8]) -> std::io::Result<()> {
    if fs::read(file).is_ok_and(|was| was == text) {
        return Ok(());
    }
    if let Some(folder) = file.parent() {
        fs::create_dir_all(folder)?;
    }
    let beside = file.with_extension(format!("{}.new", std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.create(true).truncate(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let written = options
        .open(&beside)
        .and_then(|mut out| out.write_all(text))
        .and_then(|()| fs::rename(&beside, file));
    if written.is_err() {
        let _ = fs::remove_file(&beside);
    }
    written
}
