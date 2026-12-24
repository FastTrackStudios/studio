//! The windows plug-ins' editors are put in ([`plugin_host::EditorWindows`]),
//! made with winit on a thread of their own: a window the size the editor
//! asks for, its native handle given to the plug-in, resized when it asks,
//! and its close box letting go of the editor.
//!
//! - **Linux**: X11 windows (plug-ins draw with X11, under XWayland too),
//!   the event loop on its own thread.
//! - **Windows**: the event loop on its own thread.
//! - **macOS**: AppKit wants windows on the process's main thread, which a
//!   library can't take: [`Windows::start`] gives none there. A program
//!   that gives its main thread ([`run_on_main_thread`]) gets
//!   [`MainWindows`] instead, with its hosts' main threads run in the loop.
//!
//! With no display (no `DISPLAY`, a server), there are no windows, and hosts
//! answer `NoEditor`.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, SyncSender},
    },
};

use plugin_host::{EditorWindow, EditorWindows, ParentWindow, PluginError};

mod main_loop;

pub use crate::main_loop::{MainWindows, run_on_main_thread};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, EventLoop, EventLoopProxy},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::{Window, WindowId},
};

/// What the windows' thread is asked.
enum Ask {
    Open {
        title: String,
        width: u32,
        height: u32,
        answer: SyncSender<Result<EditorWindow, PluginError>>,
    },
    Resize {
        id: u64,
        width: u32,
        height: u32,
    },
    Close {
        id: u64,
    },
}

/// Editor windows, made and kept on their own thread. A clone is the same
/// windows.
#[derive(Clone)]
pub struct Windows {
    proxy: EventLoopProxy<Ask>,
    closed: Arc<Mutex<Vec<u64>>>,
}

impl Windows {
    /// The windows' thread started, or `None` where no window can be made:
    /// no display, or macOS (see the crate's notes).
    pub fn start() -> Option<Windows> {
        if cfg!(target_os = "macos") {
            return None;
        }
        let closed = Arc::new(Mutex::new(Vec::new()));
        let kept = Arc::clone(&closed);
        let (started, proxy) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("editor windows".into())
            .spawn(move || {
                let Some(event_loop) = event_loop() else {
                    let _ = started.send(None);
                    return;
                };
                let _ = started.send(Some(event_loop.create_proxy()));
                let mut app = App {
                    windows: BTreeMap::new(),
                    next: 1,
                    closed: kept,
                };
                // Ends only with the process.
                let _ = event_loop.run_app(&mut app);
            })
            .ok()?;
        Some(Windows {
            proxy: proxy.recv().ok()??,
            closed,
        })
    }
}

/// The event loop, on any thread, X11 on Linux; `None` with no display.
fn event_loop() -> Option<EventLoop<Ask>> {
    let mut builder = EventLoop::<Ask>::with_user_event();
    #[cfg(any(target_os = "linux", target_os = "freebsd"))]
    {
        use winit::platform::x11::EventLoopBuilderExtX11;
        builder.with_x11().with_any_thread(true);
    }
    #[cfg(target_os = "windows")]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows;
        builder.with_any_thread(true);
    }
    builder.build().ok()
}

impl EditorWindows for Windows {
    fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
        let (answer, answered) = mpsc::sync_channel(1);
        self.proxy
            .send_event(Ask::Open {
                title,
                width,
                height,
                answer,
            })
            .map_err(|_| PluginError::NoEditor)?;
        answered.recv().map_err(|_| PluginError::NoEditor)?
    }

    fn resize(&self, id: u64, width: u32, height: u32) {
        let _ = self.proxy.send_event(Ask::Resize { id, width, height });
    }

    fn close(&self, id: u64) {
        let _ = self.proxy.send_event(Ask::Close { id });
    }

    fn closed(&self) -> Vec<u64> {
        std::mem::take(&mut *self.closed.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Editor windows started the first time one is opened: a host that never
/// shows an editor never touches the display.
#[derive(Default)]
pub struct OnDemand(std::sync::OnceLock<Option<Windows>>);

impl OnDemand {
    fn started(&self) -> Option<&Windows> {
        self.0.get_or_init(Windows::start).as_ref()
    }
}

impl EditorWindows for OnDemand {
    fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
        self.started().ok_or(PluginError::NoEditor)?.open(title, width, height)
    }

    fn resize(&self, id: u64, width: u32, height: u32) {
        if let Some(Some(windows)) = self.0.get() {
            windows.resize(id, width, height);
        }
    }

    fn close(&self, id: u64) {
        if let Some(Some(windows)) = self.0.get() {
            windows.close(id);
        }
    }

    fn closed(&self) -> Vec<u64> {
        match self.0.get() {
            Some(Some(windows)) => windows.closed(),
            _ => Vec::new(),
        }
    }
}

/// The windows, on their thread.
struct App {
    windows: BTreeMap<u64, Window>,
    next: u64,
    closed: Arc<Mutex<Vec<u64>>>,
}

impl App {
    fn open(&mut self, event_loop: &ActiveEventLoop, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
        let attributes = Window::default_attributes()
            .with_title(title)
            .with_inner_size(LogicalSize::new(width, height))
            .with_resizable(false);
        let window = event_loop.create_window(attributes).map_err(|_| PluginError::NoEditor)?;
        let parent = window
            .window_handle()
            .ok()
            .and_then(|handle| parent_of(handle.as_raw()))
            .ok_or(PluginError::NoEditor)?;
        let id = self.next;
        self.next += 1;
        self.windows.insert(id, window);
        Ok(EditorWindow { id, parent })
    }

    fn id_of(&self, window: WindowId) -> Option<u64> {
        self.windows.iter().find(|(_, made)| made.id() == window).map(|(id, _)| *id)
    }
}

/// A window's native handle as a plug-in is given it.
// `c_ulong` is `u64` here but `u32` on Windows, so the conversion stays.
#[allow(clippy::useless_conversion)]
fn parent_of(handle: RawWindowHandle) -> Option<ParentWindow> {
    match handle {
        RawWindowHandle::Xlib(xlib) => Some(ParentWindow::X11 {
            window: u64::from(xlib.window),
        }),
        RawWindowHandle::Xcb(xcb) => Some(ParentWindow::X11 {
            window: u64::from(xcb.window.get()),
        }),
        RawWindowHandle::Win32(win32) => Some(ParentWindow::Win32 {
            window: win32.hwnd.get() as usize,
        }),
        RawWindowHandle::AppKit(appkit) => Some(ParentWindow::Cocoa {
            view: appkit.ns_view.as_ptr() as usize,
        }),
        _ => None,
    }
}

impl ApplicationHandler<Ask> for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, event_loop: &ActiveEventLoop, ask: Ask) {
        match ask {
            Ask::Open {
                title,
                width,
                height,
                answer,
            } => {
                let _ = answer.send(self.open(event_loop, title, width, height));
            }
            Ask::Resize { id, width, height } => {
                if let Some(window) = self.windows.get(&id) {
                    let _ = window.request_inner_size(LogicalSize::new(width, height));
                }
            }
            Ask::Close { id } => {
                self.windows.remove(&id);
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        if let (WindowEvent::CloseRequested, Some(id)) = (event, self.id_of(window)) {
            self.windows.remove(&id);
            self.closed.lock().unwrap_or_else(PoisonError::into_inner).push(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use winit::raw_window_handle::{XcbWindowHandle, XlibWindowHandle};

    use super::*;

    #[test]
    fn a_windows_handle_is_named_as_its_platform_names_it_to_a_plug_in() {
        assert_eq!(
            parent_of(RawWindowHandle::Xlib(XlibWindowHandle::new(0x1c00007))),
            Some(ParentWindow::X11 { window: 0x1c00007 })
        );
        let xcb = XcbWindowHandle::new(NonZeroU32::new(42).unwrap());
        assert_eq!(parent_of(RawWindowHandle::Xcb(xcb)), Some(ParentWindow::X11 { window: 42 }));
    }

    /// A real window: needs a display, so it's run by hand (under
    /// `xvfb-run` on a machine with none): `cargo test -p plugin-window -- --ignored`.
    #[test]
    #[ignore = "needs a display"]
    fn a_window_opens_at_the_size_asked_with_a_handle_a_plug_in_can_be_given() {
        let windows = Windows::start().expect("a display");
        let opened = windows.open("A plug-in".into(), 320, 200).unwrap();
        assert!(
            matches!(opened.parent, ParentWindow::X11 { window } if window != 0) || !cfg!(target_os = "linux"),
            "{opened:?}"
        );
        windows.resize(opened.id, 400, 300);
        windows.close(opened.id);
        assert!(windows.closed().is_empty(), "closed by the host, not by hand");
        let again = windows.open("Again".into(), 100, 100).unwrap();
        assert_ne!(again.id, opened.id);
    }
}
