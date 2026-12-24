//! Editor windows on the process's main thread, with hosts' main threads
//! run inside its event loop ([`plugin_host::MainLoop`]): what macOS
//! needs, where AppKit's windows and a plug-in's views live on the main
//! thread only. [`run_on_main_thread`] takes the thread for the event loop
//! and runs the program's work on another.
//!
//! A host stepped in the loop makes its editors' windows there, so they're
//! made at once (no message to the loop, which is busy stepping it); a
//! window asked for from another thread goes through the loop's queue.

use std::{
    cell::{Cell, RefCell},
    collections::BTreeMap,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, SyncSender},
    },
    time::{Duration, Instant},
};

use plugin_host::{EditorWindow, EditorWindows, MainLoop, MainThreadWork, PluginError, Waker};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy},
    raw_window_handle::HasWindowHandle,
    window::{Window, WindowId},
};

use crate::parent_of;

/// How often adopted hosts are stepped when nothing wakes them: about a
/// screen's frame, as a host's own main thread looks.
const TICK: Duration = Duration::from_millis(16);

/// What the loop is asked from other threads.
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
    Adopt(MainThreadWork),
    Step,
    /// The program's work is done: the loop ends.
    Done,
}

/// The windows and hosts' main threads, as other threads reach them. A
/// clone is the same.
#[derive(Clone)]
pub struct MainWindows {
    proxy: EventLoopProxy<Ask>,
    closed: Arc<Mutex<Vec<u64>>>,
}

/// Take this thread (the process's main thread) for the event loop, and
/// run `work` on another with the windows; the loop ends when it returns.
/// `None` with no display, or when the loop couldn't start: `work` runs
/// with no windows then (`None` given), on this thread.
pub fn run_on_main_thread<R: Send + 'static>(work: impl FnOnce(Option<MainWindows>) -> R + Send + 'static) -> R {
    let Ok(event_loop) = event_loop() else { return work(None) };
    let closed = Arc::new(Mutex::new(Vec::new()));
    let windows = MainWindows {
        proxy: event_loop.create_proxy(),
        closed: Arc::clone(&closed),
    };
    let (finished, result) = mpsc::sync_channel(1);
    let done = windows.proxy.clone();
    std::thread::Builder::new()
        .name("main work".into())
        .spawn(move || {
            let _ = finished.send(work(Some(windows)));
            let _ = done.send_event(Ask::Done);
        })
        .expect("a thread for the program's work");
    let mut app = App { pumps: Vec::new(), closed };
    let _ = event_loop.run_app(&mut app);
    result.recv().expect("the loop ends only when the work is done")
}

fn event_loop() -> Result<EventLoop<Ask>, winit::error::EventLoopError> {
    let mut builder = EventLoop::<Ask>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        // A child's windows, not an app in the Dock.
        builder.with_activation_policy(ActivationPolicy::Accessory);
        never_ask_to_reopen_windows();
    }
    builder.build()
}

/// AppKit asks, in a modal alert on the main thread, whether to reopen
/// the windows of an app that last ended in a crash; a child stopped with
/// its engine counts. Asked so, a child never answers the engine, and
/// every plug-in after it times out (Voyager, 2026-12-20: each load 10 s,
/// then "it crashed"). Registered, not saved: it lasts this process only.
#[cfg(target_os = "macos")]
fn never_ask_to_reopen_windows() {
    use objc2::runtime::AnyObject;
    use objc2_foundation::{NSDictionary, NSNumber, NSString, NSUserDefaults};
    let key = NSString::from_str("ApplePersistenceIgnoreState");
    let yes = NSNumber::new_bool(true);
    let value: &AnyObject = &yes;
    let defaults = NSDictionary::<NSString, AnyObject>::from_slices(&[&*key], &[value]);
    // SAFETY: the dictionary is the `NSString` to object one it asks for.
    unsafe { NSUserDefaults::standardUserDefaults().registerDefaults(&defaults) };
}

// layout:allow(static) the main thread's own: the loop while it steps a host, and its windows
thread_local! {
    /// The loop, while a host is stepped in it (its windows are made then).
    static RUNNING: Cell<Option<*const ActiveEventLoop>> = const { Cell::new(None) };
    /// The windows, on the main thread.
    static MADE: RefCell<Made> = const { RefCell::new(Made { windows: BTreeMap::new(), next: 1 }) };
}

struct Made {
    windows: BTreeMap<u64, Window>,
    next: u64,
}

impl Made {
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

    fn resize(&self, id: u64, width: u32, height: u32) {
        if let Some(window) = self.windows.get(&id) {
            let _ = window.request_inner_size(LogicalSize::new(width, height));
        }
    }
}

/// With the loop, if this thread is stepping a host in it now.
fn while_running<R>(job: impl FnOnce(&ActiveEventLoop, &mut Made) -> R) -> Option<R> {
    let running = RUNNING.with(Cell::get)?;
    // SAFETY: set only while `App` steps or makes a host, from the `&ActiveEventLoop`
    // it was given, which outlives the call; this thread is that one.
    let event_loop = unsafe { &*running };
    Some(MADE.with(|made| job(event_loop, &mut made.borrow_mut())))
}

impl EditorWindows for MainWindows {
    fn open(&self, title: String, width: u32, height: u32) -> Result<EditorWindow, PluginError> {
        if let Some(made) = while_running(|event_loop, made| made.open(event_loop, title.clone(), width, height)) {
            return made;
        }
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
        if while_running(|_, made| made.resize(id, width, height)).is_none() {
            let _ = self.proxy.send_event(Ask::Resize { id, width, height });
        }
    }

    fn close(&self, id: u64) {
        if while_running(|_, made| made.windows.remove(&id)).is_none() {
            let _ = self.proxy.send_event(Ask::Close { id });
        }
    }

    fn closed(&self) -> Vec<u64> {
        std::mem::take(&mut *self.closed.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl MainLoop for MainWindows {
    fn adopt(&self, work: MainThreadWork) -> Waker {
        let _ = self.proxy.send_event(Ask::Adopt(work));
        let proxy = Mutex::new(self.proxy.clone());
        Box::new(move || {
            let _ = proxy.lock().unwrap_or_else(PoisonError::into_inner).send_event(Ask::Step);
        })
    }
}

/// The loop's own state: the hosts it steps.
struct App {
    pumps: Vec<Box<dyn FnMut() -> bool>>,
    closed: Arc<Mutex<Vec<u64>>>,
}

impl App {
    /// Step every host, with its windows made in this loop; drop those done.
    fn step(&mut self, event_loop: &ActiveEventLoop) {
        RUNNING.with(|running| running.set(Some(std::ptr::from_ref(event_loop))));
        self.pumps.retain_mut(|pump| pump());
        RUNNING.with(|running| running.set(None));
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
                let made = MADE.with(|made| made.borrow_mut().open(event_loop, title, width, height));
                let _ = answer.send(made);
            }
            Ask::Resize { id, width, height } => MADE.with(|made| made.borrow().resize(id, width, height)),
            Ask::Close { id } => {
                MADE.with(|made| made.borrow_mut().windows.remove(&id));
            }
            Ask::Adopt(work) => {
                // Made as in a step: windows it opens are made here.
                RUNNING.with(|running| running.set(Some(std::ptr::from_ref(event_loop))));
                let pump = work();
                RUNNING.with(|running| running.set(None));
                self.pumps.push(pump);
                self.step(event_loop);
            }
            Ask::Step => self.step(event_loop),
            Ask::Done => event_loop.exit(),
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, window: WindowId, event: WindowEvent) {
        if !matches!(event, WindowEvent::CloseRequested) {
            return;
        }
        let id = MADE.with(|made| {
            let mut made = made.borrow_mut();
            let id = made.windows.iter().find(|(_, made)| made.id() == window).map(|(id, _)| *id)?;
            made.windows.remove(&id);
            Some(id)
        });
        if let Some(id) = id {
            self.closed.lock().unwrap_or_else(PoisonError::into_inner).push(id);
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.pumps.is_empty() {
            event_loop.set_control_flow(ControlFlow::Wait);
            return;
        }
        self.step(event_loop);
        event_loop.set_control_flow(ControlFlow::WaitUntil(Instant::now() + TICK));
    }
}
