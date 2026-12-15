//! The windows plug-ins' editors are put in. A host asks for one the size
//! the editor wants and gives the plug-in its native handle to draw into
//! (CLAP's `set_parent`, VST3's `IPlugView::attached`, an Audio Unit's view
//! added to it). Whoever makes the windows owns them: a sandbox's child for
//! its plug-in, the app for one in its own process.

use alloc::{boxed::Box, string::String, vec::Vec};

use serde::{Deserialize, Serialize};

use crate::PluginError;

/// A native window, as the platform names it to a plug-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ParentWindow {
    /// An X11 window id (Linux).
    X11 { window: u64 },
    /// An `NSView` (macOS), as its address.
    Cocoa { view: usize },
    /// An `HWND` (Windows), as its value.
    Win32 { window: usize },
}

/// One window made for an editor: its number (what closing it names) and
/// its native handle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EditorWindow {
    pub id: u64,
    pub parent: ParentWindow,
}

/// Makes and keeps the windows editors are put in. Called on the host's
/// main thread; the windows live on whichever thread their platform wants.
// conformance:none. A real one needs a display; each host is tested
// against `plugin-host-fake`'s windows, and `plugin-window` by hand.
pub trait EditorWindows: Send + Sync {
    /// A window `width` by `height` (logical pixels), titled `title`,
    /// shown. Refused (`NoEditor`) where no window can be made (no display).
    fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError>;

    /// The editor asked for another size.
    fn resize(&self, id: u64, width: u32, height: u32);

    /// Close window `id` (its editor already let go of it).
    fn close(&self, id: u64);

    /// The windows a person closed since this was last asked: each one's
    /// editor is let go of by its host. Asking takes them.
    fn closed(&self) -> Vec<u64>;
}

/// A host's main-thread state, as the main loop is handed it: made there,
/// then stepped (what was asked of it run, what its plug-ins asked for
/// answered) until it says it's done (`false`).
pub type MainThreadWork = Box<dyn FnOnce() -> Box<dyn FnMut() -> bool> + Send>;

/// Wakes the main loop to step its hosts now rather than at its next tick.
pub type Waker = Box<dyn Fn() + Send + Sync>;

/// The process's main thread, where a platform wants plug-ins' editors
/// made (macOS: AppKit's). A host whose editors must be there runs its own
/// main thread inside it, instead of on a thread of its own.
// conformance:none. Its one implementation runs the process's event loop;
// it's tested by hand on the platform that needs it.
pub trait MainLoop: Send + Sync {
    /// Make `work`'s state on the main thread and step it every tick, and
    /// whenever the waker given back is called, until it says it's done.
    fn adopt(&self, work: MainThreadWork) -> Waker;
}
