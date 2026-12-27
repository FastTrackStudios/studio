//! The splash: while a session opens, a small window of its own says what
//! is loading, live (`loading-view`'s, from the engine's load feed), and
//! the project's windows wait until they have the project to show.
//!
//! The splash is this program again (`studio splash`), a process of its
//! own, so it's on screen while this one is still busy opening the
//! session, and its window comes and goes without the project's windows'
//! event loop. It reads the load's progress as JSON lines on its stdin
//! ([`Line`]); the same lines a web page or a phone could read.
//!
//! A load quicker than `loading::SPLASH_AFTER_MS` (counted from the
//! program's start) never shows it, and a New project never starts one.

use std::{
    cell::RefCell,
    io::{BufRead, Write},
    path::Path,
    process::{Child, ChildStdin, Command, Stdio},
    rc::Rc,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use crate::{hub::Hub, screen::Platform};
use loading::{Opening, Progress};
use serde::{Deserialize, Serialize};
use studio_engine::{Engine, load_feed::Feed};

#[cfg(feature = "window")]
pub(crate) mod picture;

/// One line the splash reads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "say", rename_all = "snake_case")]
pub enum Line {
    /// Open the window now, showing `progress`.
    Show {
        progress: Progress,
    },
    /// The load moved on.
    Progress {
        progress: Progress,
    },
    /// The project's windows are up: go.
    Close,
    Picture {
        path: std::path::PathBuf,
        stamp: String,
    },
}

/// What to tell the splash about `progress`, `since_start_ms` into the
/// program, the splash `showing` or not yet: nothing until the load has
/// taken longer than the threshold, then the window, then every change.
pub fn next_line(progress: &Progress, showing: bool, since_start_ms: f64) -> Option<Line> {
    if showing {
        return Some(Line::Progress {
            progress: progress.clone(),
        });
    }
    (!progress.finished() && since_start_ms >= loading::SPLASH_AFTER_MS).then(|| Line::Show {
        progress: progress.clone(),
    })
}

/// Whether Studio started this way opens a session big enough to load:
/// a file that's there, or a folder holding a session, hosted here, on a
/// screen. A new session (a folder not made yet, or made empty by taking
/// its lock) opens at once: no splash.
pub fn wanted(
    path: Option<&Path>,
    setlists: &[String],
    headless: bool,
    joining: bool,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    if headless || joining || env("STUDIO_SPLASH").as_deref() == Some("0") {
        return None;
    }
    match path {
        Some(path) if something_to_read(path) => Some(
            path.file_stem()
                .map_or_else(|| path.display().to_string(), |name| name.to_string_lossy().into_owned()),
        ),
        Some(_) => None,
        None => setlists.last().cloned(),
    }
}

/// Whether opening `path` reads something: a file there, or a folder
/// with its `.session` or the history of one not saved yet.
fn something_to_read(path: &Path) -> bool {
    if !path.is_dir() {
        return path.exists();
    }
    // `session_history::HISTORY`, as `home.rs` names it too.
    launcher_home::session_file(&launcher_home::files::Disk, path).is_some_and(|file| file.exists())
        || path.join(".session-history").exists()
}

/// The splash process, its stdin ours to write.
pub struct Splash {
    child: Child,
    stdin: ChildStdin,
}

impl Splash {
    /// This program started as the splash for `name`; its window opens
    /// only when told ([`Line::Show`]). `None` (and said why) if it can't start.
    pub fn spawn(name: &str) -> Option<Splash> {
        let me = std::env::current_exe().ok()?;
        let spawned = Command::new(me)
            .arg("splash")
            .arg(name)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn();
        match spawned {
            Ok(mut child) => {
                let stdin = child.stdin.take()?;
                #[cfg(feature = "window")]
                picture::listen(&mut child);
                Some(Splash { child, stdin })
            }
            Err(why) => {
                tracing::warn!(%why, "no splash: the session opens without one");
                None
            }
        }
    }

    fn say(&mut self, line: &Line) -> bool {
        let text = serde_json::to_string(line).expect("our own values serialize");
        writeln!(self.stdin, "{text}").and_then(|()| self.stdin.flush()).is_ok()
    }

    /// Told every change of `feed`'s load on a thread of its own, from
    /// `started` (the program's start), until closed.
    pub fn follow(self, feed: Feed, mut picture: Option<std::sync::Weak<Engine>>, started: Instant) -> Following {
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = stop.clone();
        let _ = std::thread::Builder::new().name("splash".into()).spawn(move || {
            let mut splash = self;
            let (mut showing, mut told) = (false, u64::MAX);
            while !stopping.load(Ordering::Acquire) {
                if let Some(owner) = picture.as_ref() {
                    if let Some((path, stamp)) = owner.upgrade().and_then(|engine| engine.picture_cache()) {
                        if path.is_file() {
                            let _ = splash.say(&Line::Picture { path, stamp });
                        }
                    } else if started.elapsed() < Duration::from_secs(2) {
                        std::thread::sleep(Duration::from_millis(15));
                        continue;
                    }
                    picture = None;
                }
                let version = feed.version();
                if (version != told || !showing)
                    && let Some(line) = feed
                        .progress()
                        .and_then(|progress| next_line(&progress, showing, started.elapsed().as_secs_f64() * 1_000.0))
                {
                    showing |= matches!(line, Line::Show { .. });
                    if !splash.say(&line) {
                        break;
                    }
                    told = version;
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            // Reap here. Neither a blocked pipe nor a driver core dump
            // can hold up the first frame in the parent.
            let _ = splash.say(&Line::Close);
            drop(splash.stdin);
            let _ = splash.child.wait();
        });
        Following { stop }
    }
}

/// A splash being told the load.
pub struct Following {
    stop: Arc<AtomicBool>,
}

impl Following {
    /// The windows are up: the splash goes.
    pub fn close(self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// Every window given the project before any is shown (`crate::opening`).
pub fn catch_up(platforms: &[Platform], hub: &Rc<RefCell<Hub>>, engine: &Engine, now_ms: fn() -> f64, within: Duration) {
    let studios: Vec<_> = platforms.iter().map(|platform| platform.studio.clone()).collect();
    crate::opening::catch_up(&studios, hub, engine, now_ms, within, || {});
}

/// The load of `name` begun on `engine`, when the app opens one at start.
pub fn begin(engine: &Engine, name: &str, path: Option<&Path>) {
    let opening = match path {
        Some(path) if path.is_dir() || path.extension().is_some_and(|e| e == "session") => Opening::Session,
        Some(_) => Opening::Import,
        None => Opening::SetlistSong,
    };
    engine.loading.begin(name, opening);
}

// ── the splash's own process ────────────────────────────────────────────

/// What the splash's window shows, from its stdin.
#[cfg(feature = "window")]
#[derive(Default)]
struct Told {
    picture: Option<Arc<picture::Picture>>,
    progress: Option<Progress>,
    show: bool,
    version: u64,
}

/// What the splash's stdin said, and what wakes the window when it says more.
type Shared = Arc<(Mutex<Told>, Condvar)>;

#[cfg(feature = "window")]
thread_local! {
    // layout:allow(static) what the splash's stdin said, handed to its window's root (a fn pointer takes no arguments)
    static TOLD: RefCell<Option<Shared>> = const { RefCell::new(None) };
}

/// `studio splash <name>`: read the load's lines, open the window when
/// told, end when told (or when the app that started it is gone).
#[cfg(feature = "window")]
pub fn run(name: &str) -> Result<(), String> {
    let told = Arc::new((Mutex::new(Told::default()), Condvar::new()));
    let reading = told.clone();
    std::thread::Builder::new()
        .name("splash stdin".into())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                let Ok(line) = serde_json::from_str::<Line>(&line) else { continue };
                let (lock, wake) = &*reading;
                let mut told = lock.lock().unwrap_or_else(PoisonError::into_inner);
                match line {
                    Line::Show { progress } => {
                        told.show = true;
                        told.progress = Some(progress);
                    }
                    Line::Progress { progress } => told.progress = Some(progress),
                    Line::Picture { path, stamp } => told.picture = picture::Picture::read(&path, &stamp).map(Arc::new),
                    Line::Close => break,
                }
                told.version += 1;
                wake.notify_all();
            }
            // Closed, or the app is gone: so is the splash.
            // The render thread can still be in EGL. exit() would run
            // driver atexit handlers concurrently with that thread.
            #[cfg(unix)]
            // SAFETY: dedicated disposable child, no files to flush.
            unsafe {
                libc::_exit(0)
            }
            #[cfg(not(unix))]
            std::process::exit(0);
        })
        .map_err(|why| why.to_string())?;
    // Nothing on screen until the load has taken long enough to show.
    {
        let (lock, wake) = &*told;
        let mut shown = lock.lock().unwrap_or_else(PoisonError::into_inner);
        while !shown.show {
            shown = wake.wait(shown).unwrap_or_else(PoisonError::into_inner);
        }
    }
    let has_picture = told.0.lock().unwrap_or_else(PoisonError::into_inner).picture.is_some();
    TOLD.with(|slot| *slot.borrow_mut() = Some(told));
    let config = app_shell_native::Config {
        title: format!("Opening {name}"),
        size: if has_picture {
            super::native::window_size()
        } else {
            loading_view::WINDOW
        },
        // Its own id: a desktop's rules for Studio's windows (full screen)
        // aren't the splash's.
        app_id: Some("studio-splash".into()),
        ..app_shell_native::Config::default()
    };
    app_shell_native::launch(splash_window, no_popout, config);
    Ok(())
}

/// The splash opens no other window.
#[cfg(feature = "window")]
fn no_popout(_: app_shell::WindowId) -> dioxus::prelude::Element {
    use dioxus::prelude::*;
    rsx! {}
}

#[cfg(feature = "window")]
fn splash_window() -> dioxus::prelude::Element {
    use dioxus::prelude::*;
    let Some(told) = TOLD.with(|slot| slot.borrow().clone()) else {
        return rsx! {};
    };
    let picture = told.0.lock().unwrap_or_else(PoisonError::into_inner).picture.clone();
    if let Some(picture) = picture {
        return picture::window(picture);
    }
    let mut progress = use_signal(|| told.0.lock().unwrap_or_else(PoisonError::into_inner).progress.clone());
    use_future(move || {
        let told = told.clone();
        async move {
            let mut seen = 0;
            loop {
                futures_timer::Delay::new(Duration::from_millis(16)).await;
                let now = {
                    let told = told.0.lock().unwrap_or_else(PoisonError::into_inner);
                    (told.version != seen).then(|| (told.version, told.progress.clone()))
                };
                if let Some((version, shown)) = now {
                    seen = version;
                    progress.set(shown);
                }
            }
        }
    });
    rsx! {
        div { style: "position:fixed; inset:0;",
            loading_view::LoadingView { progress, app: crate::launch::product().name() }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loading::Report;

    fn progress() -> Progress {
        Progress::began("Song", Opening::Session, 0.0)
    }

    #[test]
    fn nothing_shows_before_the_threshold_then_the_window_then_every_change() {
        assert_eq!(next_line(&progress(), false, loading::SPLASH_AFTER_MS - 1.0), None);
        assert!(matches!(
            next_line(&progress(), false, loading::SPLASH_AFTER_MS),
            Some(Line::Show { .. })
        ));
        assert!(matches!(next_line(&progress(), true, 5_000.0), Some(Line::Progress { .. })));
    }

    #[test]
    fn a_load_over_before_the_threshold_never_shows_a_splash() {
        let finished = progress().apply(&Report::Finished, 100.0).unwrap();
        assert_eq!(next_line(&finished, false, 10_000.0), None);
    }

    #[test]
    fn only_a_session_there_opened_on_a_screen_by_its_host_has_a_splash() {
        let root = tempfile::tempdir().unwrap();
        let none = |_: &str| None;
        let there = root.path().join("Song");
        std::fs::create_dir(&there).unwrap();
        let made = root.path().join("Made");
        std::fs::create_dir(&made).unwrap();
        assert_eq!(
            wanted(Some(&made), &[], false, false, &none),
            None,
            "a New project's folder, made by taking its lock"
        );
        std::fs::write(there.join("Song.session"), "").unwrap();
        assert_eq!(wanted(Some(&there), &[], false, false, &none), Some("Song".into()));
        assert_eq!(
            wanted(Some(&root.path().join("New Song")), &[], false, false, &none),
            None,
            "a New project is instant"
        );
        assert_eq!(wanted(Some(&there), &[], true, false, &none), None, "headless");
        assert_eq!(wanted(Some(&there), &[], false, true, &none), None, "joining: the host loaded it");
        assert_eq!(
            wanted(None, &["recital".into()], false, false, &none),
            Some("recital".into()),
            "a setlist's first song"
        );
        assert_eq!(wanted(None, &[], false, false, &none), None);
        assert_eq!(
            wanted(Some(&there), &[], false, false, &|name| (name == "STUDIO_SPLASH")
                .then(|| "0".into())),
            None,
            "turned off"
        );
    }

    #[test]
    fn lines_read_back_as_written() {
        for line in [
            Line::Show { progress: progress() },
            Line::Progress { progress: progress() },
            Line::Close,
        ] {
            let text = serde_json::to_string(&line).unwrap();
            assert_eq!(serde_json::from_str::<Line>(&text).unwrap(), line);
        }
        assert_eq!(serde_json::to_string(&Line::Close).unwrap(), r#"{"say":"close"}"#);
    }
}
