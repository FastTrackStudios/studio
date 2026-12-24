//! Editor windows with no display: each one opened is remembered (its
//! title and size), and a test can close one as a person would.

use std::sync::{Mutex, PoisonError};

use plugin_host::{EditorWindow, EditorWindows, MainLoop, MainThreadWork, ParentWindow, PluginError, Waker};

/// One window as the fake keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FakeWindow {
    pub id: u64,
    pub title: String,
    pub size: (u32, u32),
    pub open: bool,
}

/// [`EditorWindows`] in memory. Its handles are X11-shaped, numbered from
/// 1000 so they're never a real window's by accident.
#[derive(Default)]
pub struct FakeWindows {
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    windows: Vec<FakeWindow>,
    closed_by_hand: Vec<u64>,
    /// Refuse every open: a machine with no display.
    refusing: bool,
}

impl FakeWindows {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every window ever opened, in order.
    pub fn windows(&self) -> Vec<FakeWindow> {
        self.held().windows.clone()
    }

    /// Window `id` closed by its close box: its editor is let go of when
    /// the host next asks [`EditorWindows::closed`].
    pub fn close_by_hand(&self, id: u64) {
        let mut held = self.held();
        if let Some(window) = held.windows.iter_mut().find(|window| window.id == id && window.open) {
            window.open = false;
            held.closed_by_hand.push(id);
        }
    }

    /// From now on, no window can be made.
    pub fn refuse(&self) {
        self.held().refusing = true;
    }
}

impl EditorWindows for FakeWindows {
    fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
        let mut held = self.held();
        if held.refusing {
            return Err(PluginError::NoEditor);
        }
        let id = 1000 + held.windows.len() as u64;
        held.windows.push(FakeWindow {
            id,
            title,
            size: (width, height),
            open: true,
        });
        Ok(EditorWindow {
            id,
            parent: ParentWindow::X11 { window: id },
        })
    }

    fn resize(&self, id: u64, width: u32, height: u32) {
        if let Some(window) = self.held().windows.iter_mut().find(|window| window.id == id) {
            window.size = (width, height);
        }
    }

    fn close(&self, id: u64) {
        if let Some(window) = self.held().windows.iter_mut().find(|window| window.id == id) {
            window.open = false;
        }
    }

    fn closed(&self) -> Vec<u64> {
        std::mem::take(&mut self.held().closed_by_hand)
    }
}

/// [`MainLoop`] on a thread of its own: each host adopted is made there
/// and stepped every millisecond, and at once when woken. It counts the
/// hosts it was handed and the steps it took.
#[derive(Default)]
pub struct FakeMainLoop {
    counts: std::sync::Arc<Mutex<(usize, usize)>>,
    thread: Mutex<Option<std::thread::ThreadId>>,
}

impl FakeMainLoop {
    /// How many hosts were handed to it, and how many steps it has taken.
    pub fn counts(&self) -> (usize, usize) {
        *self.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The thread the last host adopted runs on.
    pub fn thread(&self) -> Option<std::thread::ThreadId> {
        *self.thread.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl MainLoop for FakeMainLoop {
    fn adopt(&self, work: MainThreadWork) -> Waker {
        let (wake, woken) = std::sync::mpsc::channel::<()>();
        let (started, thread) = std::sync::mpsc::sync_channel(1);
        let counts = std::sync::Arc::clone(&self.counts);
        counts.lock().unwrap_or_else(PoisonError::into_inner).0 += 1;
        std::thread::spawn(move || {
            let _ = started.send(std::thread::current().id());
            let mut step = work();
            loop {
                counts.lock().unwrap_or_else(PoisonError::into_inner).1 += 1;
                if !step() {
                    return;
                }
                match woken.recv_timeout(std::time::Duration::from_millis(1)) {
                    Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
                    // Nothing will wake it again; it steps on until done.
                    Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {}
                }
            }
        });
        *self.thread.lock().unwrap_or_else(PoisonError::into_inner) = thread.recv().ok();
        let wake = Mutex::new(wake);
        Box::new(move || {
            let _ = wake.lock().unwrap_or_else(PoisonError::into_inner).send(());
        })
    }
}
