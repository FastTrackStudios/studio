//! A plug-in's editor in a window of the host's: its view attached to the
//! window, the frame it asks to be resized through, and the run loop a
//! Linux view registers its file descriptors and timers with, run on the
//! host's main thread between jobs.

use std::{
    cell::RefCell,
    ffi::c_void,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use plugin_host::{EditorToken, EditorWindows, ParentWindow, PluginError};
use vst3::{
    Class, ComPtr, ComRef, ComWrapper,
    Steinberg::{
        FIDString, IPlugFrame, IPlugFrameTrait, IPlugView, IPlugViewTrait,
        Linux::{
            FileDescriptor, IEventHandler, IEventHandlerTrait, IRunLoop, IRunLoopTrait, ITimerHandler, ITimerHandlerTrait, TimerInterval,
        },
        ViewRect, kInvalidArgument, kPlatformTypeHWND, kPlatformTypeNSView, kPlatformTypeX11EmbedWindowID, kResultFalse, kResultOk,
        tresult,
    },
};

/// The size an editor gets when it won't say what it wants.
const FALLBACK_SIZE: (u32, u32) = (640, 480);

/// An open editor: its view, and the window it's shown in when the host
/// has windows (without, the view is only kept, as before there were any).
pub struct Editor {
    pub token: EditorToken,
    view: ComPtr<IPlugView>,
    shown: Option<Shown>,
}

struct Shown {
    windows: Arc<dyn EditorWindows>,
    window: u64,
    _frame: ComWrapper<Frame>,
}

impl Editor {
    /// `view` kept, and put in a new window of `windows` at the size it
    /// asks for when there are windows. Refused (`NoEditor`, nothing left
    /// open) when no window can be made or the view won't be attached.
    pub fn open(
        view: ComPtr<IPlugView>,
        token: EditorToken,
        title: String,
        windows: Option<&Arc<dyn EditorWindows>>,
        run_loop: &Rc<RunLoop>,
    ) -> Result<Editor, PluginError> {
        let Some(windows) = windows else {
            return Ok(Editor { token, view, shown: None });
        };
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: a live view writing our rectangle.
        let asked = unsafe { view.getSize(&mut rect) } == kResultOk;
        let (width, height) = if asked {
            size_of(&rect).unwrap_or(FALLBACK_SIZE)
        } else {
            FALLBACK_SIZE
        };
        let window = windows.open(title, width, height)?;
        let frame = ComWrapper::new(Frame {
            windows: Arc::clone(windows),
            window: window.id,
            run_loop: Rc::clone(run_loop),
        });
        let (parent, platform) = native(window.parent);
        let attached = frame.to_com_ptr::<IPlugFrame>().is_some_and(|plug_frame| {
            // SAFETY: a live view; the frame is kept with the editor, so it
            // outlives the view's use of it (`Drop` takes it back first).
            unsafe { view.setFrame(plug_frame.as_ptr()) };
            // SAFETY: a live view; the window's handle, of the platform's type.
            (unsafe { view.attached(parent, platform) }) == kResultOk
        });
        if !attached {
            // SAFETY: a live view, let go of its frame.
            unsafe { view.setFrame(std::ptr::null_mut()) };
            windows.close(window.id);
            return Err(PluginError::NoEditor);
        }
        Ok(Editor {
            token,
            view,
            shown: Some(Shown {
                windows: Arc::clone(windows),
                window: window.id,
                _frame: frame,
            }),
        })
    }

    /// The window it's shown in, if it is.
    pub fn window(&self) -> Option<u64> {
        self.shown.as_ref().map(|shown| shown.window)
    }
}

impl Drop for Editor {
    fn drop(&mut self) {
        if let Some(shown) = &self.shown {
            // SAFETY: a live view, attached in `open`; it lets go of the
            // window, then of its frame, before the window goes.
            unsafe {
                self.view.removed();
                self.view.setFrame(std::ptr::null_mut());
            }
            shown.windows.close(shown.window);
        }
    }
}

/// A rectangle's size, when it has one.
fn size_of(rect: &ViewRect) -> Option<(u32, u32)> {
    let width = u32::try_from(rect.right - rect.left).ok().filter(|width| *width > 0)?;
    let height = u32::try_from(rect.bottom - rect.top).ok().filter(|height| *height > 0)?;
    Some((width, height))
}

/// A window's handle as VST3 takes it, and its platform type.
fn native(parent: ParentWindow) -> (*mut c_void, FIDString) {
    match parent {
        ParentWindow::X11 { window } => (window as usize as *mut c_void, kPlatformTypeX11EmbedWindowID),
        ParentWindow::Cocoa { view } => (view as *mut c_void, kPlatformTypeNSView),
        ParentWindow::Win32 { window } => (window as *mut c_void, kPlatformTypeHWND),
    }
}

/// The frame a view is shown in: its resizes go to its window, and on
/// Linux it is the host's run loop too (a view asks its frame for one).
struct Frame {
    windows: Arc<dyn EditorWindows>,
    window: u64,
    run_loop: Rc<RunLoop>,
}

impl Class for Frame {
    type Interfaces = (IPlugFrame, IRunLoop);
}

impl IPlugFrameTrait for Frame {
    unsafe fn resizeView(&self, view: *mut IPlugView, size: *mut ViewRect) -> tresult {
        // SAFETY: the view's own rectangle, if it gave one.
        let Some(rect) = (unsafe { size.as_mut() }) else {
            return kInvalidArgument;
        };
        let Some((width, height)) = size_of(rect) else {
            return kInvalidArgument;
        };
        self.windows.resize(self.window, width, height);
        // SAFETY: the view asking, alive while it asks.
        if let Some(view) = unsafe { ComRef::from_raw(view) } {
            // SAFETY: a live view, told the size it asked for.
            unsafe { view.onSize(rect) };
        }
        kResultOk
    }
}

impl IRunLoopTrait for Frame {
    unsafe fn registerEventHandler(&self, handler: *mut IEventHandler, fd: FileDescriptor) -> tresult {
        // SAFETY: the plug-in's handler, alive while it's registered (we hold a reference).
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }) else {
            return kInvalidArgument;
        };
        self.run_loop.handlers.borrow_mut().push((handler.to_com_ptr(), fd));
        kResultOk
    }

    unsafe fn unregisterEventHandler(&self, handler: *mut IEventHandler) -> tresult {
        let mut handlers = self.run_loop.handlers.borrow_mut();
        let before = handlers.len();
        handlers.retain(|(held, _)| held.as_ptr() != handler);
        if handlers.len() < before { kResultOk } else { kResultFalse }
    }

    unsafe fn registerTimer(&self, handler: *mut ITimerHandler, milliseconds: TimerInterval) -> tresult {
        // SAFETY: the plug-in's handler, alive while it's registered (we hold a reference).
        let Some(handler) = (unsafe { ComRef::from_raw(handler) }) else {
            return kInvalidArgument;
        };
        let every = Duration::from_millis(milliseconds.max(1));
        self.run_loop.timers.borrow_mut().push(Timer {
            handler: handler.to_com_ptr(),
            every,
            due: Instant::now() + every,
        });
        kResultOk
    }

    unsafe fn unregisterTimer(&self, handler: *mut ITimerHandler) -> tresult {
        let mut timers = self.run_loop.timers.borrow_mut();
        let before = timers.len();
        timers.retain(|timer| timer.handler.as_ptr() != handler);
        if timers.len() < before { kResultOk } else { kResultFalse }
    }
}

/// What views registered to be called on the main thread: handlers for
/// file descriptors that become readable, and timers.
#[derive(Default)]
pub struct RunLoop {
    handlers: RefCell<Vec<(ComPtr<IEventHandler>, FileDescriptor)>>,
    timers: RefCell<Vec<Timer>>,
}

struct Timer {
    handler: ComPtr<ITimerHandler>,
    every: Duration,
    due: Instant,
}

impl RunLoop {
    /// Call what's due: each handler whose descriptor is ready, each timer
    /// whose time has come. What's called may register or unregister, so
    /// it's called from a copy.
    pub fn run(&self, now: Instant) {
        let handlers: Vec<_> = self.handlers.borrow().iter().map(|(handler, fd)| (handler.clone(), *fd)).collect();
        for (handler, fd) in handlers.into_iter().filter(|(_, fd)| readable(*fd)) {
            // SAFETY: a live handler, registered for this descriptor.
            unsafe { handler.onFDIsSet(fd) };
        }
        let due: Vec<_> = self
            .timers
            .borrow_mut()
            .iter_mut()
            .filter(|timer| timer.due <= now)
            .map(|timer| {
                timer.due = now + timer.every;
                timer.handler.clone()
            })
            .collect();
        for handler in due {
            // SAFETY: a live handler, registered as a timer.
            unsafe { handler.onTimer() };
        }
    }
}

/// Whether `fd` has something to read (or hung up), not waiting.
#[cfg(unix)]
fn readable(fd: FileDescriptor) -> bool {
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one pollfd of ours, no wait.
    (unsafe { libc::poll(&mut poll, 1, 0) }) > 0 && poll.revents != 0
}

/// No descriptors to watch off Unix (the run loop is Linux's).
#[cfg(not(unix))]
fn readable(_: FileDescriptor) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rectangle_has_a_size_only_when_it_isnt_empty() {
        let rect = |right, bottom| ViewRect {
            left: 10,
            top: 20,
            right,
            bottom,
        };
        assert_eq!(size_of(&rect(330, 180)), Some((320, 160)));
        assert_eq!(size_of(&rect(10, 180)), None);
        assert_eq!(size_of(&rect(5, 180)), None);
    }

    #[test]
    fn a_window_is_handed_over_as_its_platforms_type() {
        // The plug-in reads the type's text; the same constant needn't sit
        // at one address in every build, so it is the text that's compared.
        // SAFETY: each is one of the SDK's NUL-terminated constants.
        let text = |platform: FIDString| unsafe { std::ffi::CStr::from_ptr(platform) };
        let (parent, platform) = native(ParentWindow::X11 { window: 0x2a00007 });
        assert_eq!((parent as usize, text(platform)), (0x2a00007, text(kPlatformTypeX11EmbedWindowID)));
        assert_eq!(text(native(ParentWindow::Cocoa { view: 0x1000 }).1), text(kPlatformTypeNSView));
        assert_eq!(text(native(ParentWindow::Win32 { window: 0x10 }).1), text(kPlatformTypeHWND));
    }

    /// A handler counting its calls.
    #[derive(Default)]
    struct Counting(std::cell::Cell<u32>);

    impl Class for Counting {
        type Interfaces = (ITimerHandler, IEventHandler);
    }

    impl ITimerHandlerTrait for Counting {
        unsafe fn onTimer(&self) {
            self.0.set(self.0.get() + 1);
        }
    }

    impl IEventHandlerTrait for Counting {
        unsafe fn onFDIsSet(&self, _: FileDescriptor) {
            self.0.set(self.0.get() + 1);
        }
    }

    fn frame(windows: &Arc<plugin_host_fake::windows::FakeWindows>, window: u64) -> ComWrapper<Frame> {
        ComWrapper::new(Frame {
            windows: Arc::clone(windows) as Arc<dyn EditorWindows>,
            window,
            run_loop: Rc::default(),
        })
    }

    #[test]
    fn a_view_asking_for_a_size_resizes_its_window() {
        let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
        let window = windows.open("editor".into(), 320, 160).unwrap();
        let frame = frame(&windows, window.id);
        let mut rect = ViewRect {
            left: 0,
            top: 0,
            right: 500,
            bottom: 300,
        };
        // SAFETY: our rectangle; no view (none to tell).
        assert_eq!(unsafe { frame.resizeView(std::ptr::null_mut(), &mut rect) }, kResultOk);
        assert_eq!(windows.windows()[0].size, (500, 300));
        let mut empty = ViewRect {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        // SAFETY: as above.
        assert_eq!(unsafe { frame.resizeView(std::ptr::null_mut(), &mut empty) }, kInvalidArgument);
    }

    #[test]
    fn a_timer_fires_when_due_until_its_let_go_of() {
        let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
        let frame = frame(&windows, 1000);
        let counting = ComWrapper::new(Counting::default());
        let timer = counting.to_com_ptr::<ITimerHandler>().unwrap();
        // SAFETY: a live handler of ours.
        assert_eq!(unsafe { frame.registerTimer(timer.as_ptr(), 20) }, kResultOk);
        let start = Instant::now();
        frame.run_loop.run(start);
        assert_eq!(counting.0.get(), 0, "not yet due");
        frame.run_loop.run(start + Duration::from_millis(25));
        assert_eq!(counting.0.get(), 1);
        // SAFETY: the handler registered above.
        assert_eq!(unsafe { frame.unregisterTimer(timer.as_ptr()) }, kResultOk);
        frame.run_loop.run(start + Duration::from_secs(1));
        assert_eq!(counting.0.get(), 1);
        assert!(frame.run_loop.timers.borrow().is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn a_handler_is_called_when_its_descriptor_has_something_to_read() {
        let windows = Arc::new(plugin_host_fake::windows::FakeWindows::default());
        let frame = frame(&windows, 1000);
        let counting = ComWrapper::new(Counting::default());
        let handler = counting.to_com_ptr::<IEventHandler>().unwrap();
        let mut ends = [0; 2];
        // SAFETY: two descriptors for a pipe of ours.
        assert_eq!(unsafe { libc::pipe(ends.as_mut_ptr()) }, 0);
        // SAFETY: a live handler of ours, the pipe's read end.
        unsafe { frame.registerEventHandler(handler.as_ptr(), ends[0]) };
        frame.run_loop.run(Instant::now());
        assert_eq!(counting.0.get(), 0, "nothing to read");
        // SAFETY: one byte into the pipe's write end.
        unsafe { libc::write(ends[1], b"x".as_ptr().cast(), 1) };
        frame.run_loop.run(Instant::now());
        assert_eq!(counting.0.get(), 1);
        // SAFETY: the handler registered above; our pipe, closed.
        unsafe {
            frame.unregisterEventHandler(handler.as_ptr());
            libc::close(ends[0]);
            libc::close(ends[1]);
        }
    }
}
