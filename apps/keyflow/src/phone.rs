//! What a phone's Keyflow has that a computer's hasn't (the `phone`
//! feature; `keyflow-ios`):
//!
//! - its charts are in the app's own Documents, which the Files app shows
//!   as On My iPhone › Keyflow ([`charts`]);
//! - files come to it from outside: opened with Keyflow in the Files app,
//!   shared to it, or picked with Import ([`arrivals`]);
//! - its on-screen keyboard covers the foot of the page ([`keyboards`]);
//! - a crash is written to Documents, and sent on the next launch
//!   ([`prepare`], [`started`]).
//!
//! What asks UIKit is `phone/ios.rs`.

#[cfg(target_os = "ios")]
#[path = "phone/ios.rs"]
pub mod ios;

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex, PoisonError};

use futures_channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};

/// A file handed to the app: its name, where it is, and what's in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Arrival {
    pub name: String,
    pub path: PathBuf,
    pub read: Result<Vec<u8>, String>,
}

impl Arrival {
    /// The file at `path`, read.
    #[cfg(any(target_os = "ios", test))]
    pub fn read(path: &Path) -> Arrival {
        Arrival {
            name: path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
            path: path.to_owned(),
            read: std::fs::read(path).map_err(|why| format!("it couldn't be read: {why}")),
        }
    }
}

/// What UIKit tells the window, before the window is there or after: kept
/// until the window takes the other end.
struct Told<T> {
    tell: UnboundedSender<T>,
    hears: Mutex<Option<UnboundedReceiver<T>>>,
}

impl<T> Told<T> {
    fn new() -> Told<T> {
        let (tell, hears) = unbounded();
        Told {
            tell,
            hears: Mutex::new(Some(hears)),
        }
    }

    fn say(&self, what: T) {
        // The window gone: nothing to tell.
        let _ = self.tell.unbounded_send(what);
    }

    /// The window's end, once.
    fn take(&self) -> Option<UnboundedReceiver<T>> {
        self.hears.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

// layout:allow(static) files iOS hands the app, which may be before its window is made
static ARRIVED: LazyLock<Told<Vec<Arrival>>> = LazyLock::new(Told::new);
// layout:allow(static) the on-screen keyboard's height, told by UIKit's notification
static KEYBOARD: LazyLock<Told<f64>> = LazyLock::new(Told::new);
// layout:allow(static) the app coming to the front and going behind, told by its scene
static FRONT: LazyLock<Told<bool>> = LazyLock::new(Told::new);

// layout:allow(static) what the system's paste button was pressed with
static PASTED: LazyLock<Told<String>> = LazyLock::new(Told::new);

/// What the system's paste button is pressed with, each time.
pub fn pastes() -> Option<UnboundedReceiver<String>> {
    PASTED.take()
}

/// The system's paste button was pressed: `text` was on the clipboard.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn pasted(text: String) {
    PASTED.say(text);
}

/// Files opened with Keyflow or picked, a list for each time.
pub fn arrivals() -> Option<UnboundedReceiver<Vec<Arrival>>> {
    ARRIVED.take()
}

/// How much of the page's foot the on-screen keyboard covers, logical px, as it changes.
pub fn keyboards() -> Option<UnboundedReceiver<f64>> {
    KEYBOARD.take()
}

/// Whether Keyflow is the app on screen, as it changes.
pub fn fronts() -> Option<UnboundedReceiver<bool>> {
    FRONT.take()
}

/// Keyflow came to the front, or went behind the others.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn front(front: bool) {
    FRONT.say(front);
}

/// Files that came from outside.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn arrived(files: Vec<Arrival>) {
    if !files.is_empty() {
        ARRIVED.say(files);
    }
}

/// The on-screen keyboard now covers `covers` logical px of the page's foot.
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub fn keyboard(covers: f64) {
    KEYBOARD.say(covers);
}

/// Where the charts are: the app's Documents (`<data>/keyflow-ios` off a phone).
pub fn charts() -> PathBuf {
    if cfg!(target_os = "ios") {
        // An iOS app's HOME is its own container.
        std::env::var_os("HOME").map_or_else(|| PathBuf::from("Documents"), |home| PathBuf::from(home).join("Documents"))
    } else {
        dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("keyflow-ios")
    }
}

/// The chart of the library at `path`, when the file opened is one of
/// `charts` already (from the Files app, in Keyflow's own folder): it is
/// opened as it is, not brought in again.
pub fn already_here(path: &Path, charts: &[String]) -> Option<String> {
    let whole = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
    let path = whole(path);
    charts.iter().find(|chart| whole(Path::new(chart)) == path).cloned()
}

/// First thing in `main`, before any thread: the screen's pace, and a
/// panic written where the next launch finds it.
pub fn prepare() {
    for (name, value) in [
        // Frames at the screen's rate (CADisplayLink paces Blitz to it).
        ("FTS_MAX_FPS", "120"),
        // No composited layers: Blitz's are clipped one safe-area inset short under a notch.
        ("FTS_NO_COMPOSITE", "1"),
    ] {
        if cfg!(target_os = "ios") && std::env::var_os(name).is_none() {
            // SAFETY: first thing in `main`, before any thread is started.
            unsafe { std::env::set_var(name, value) };
        }
    }
    let _ = std::fs::create_dir_all(charts());
    crash_report::catch_panics(charts());
    crash_report::collector_from_bundle();
}

/// Once telemetry is up: earlier crashes sent.
pub fn started(exporting: bool, flush: impl FnOnce()) {
    if crash_report::report(&charts(), exporting) > 0 {
        flush();
    }
}

#[cfg(test)]
mod tests {
    use super::{Arrival, Told, already_here};

    #[test]
    fn a_file_opened_before_the_window_is_there_waits_for_it() {
        let told = Told::new();
        told.say(1);
        let mut hears = told.take().expect("the window's end");
        told.say(2);
        assert_eq!((hears.try_recv(), hears.try_recv()), (Ok(1), Ok(2)));
        assert!(told.take().is_none(), "one window");
    }

    #[test]
    fn a_file_is_read_and_one_of_keyflows_own_is_known() {
        let folder = tempfile::tempdir().expect("a folder");
        let path = folder.path().join("boats.kf");
        assert!(Arrival::read(&path).read.is_err(), "not there");
        std::fs::write(&path, "Paper Boats").expect("written");
        let arrival = Arrival::read(&path);
        assert_eq!((arrival.name.as_str(), arrival.read), ("boats.kf", Ok(b"Paper Boats".to_vec())));
        let charts = [path.display().to_string()];
        assert_eq!(already_here(&path, &charts), Some(charts[0].clone()));
        assert_eq!(already_here(&folder.path().join("other.kf"), &charts), None);
    }
}
