//! An Audio Unit's own view (its Cocoa UI) shown in a window. AppKit's
//! views live on the main thread only, so each editor is work the main
//! loop adopts: the view is made there (the AU's view factory, from the
//! bundle the AU names), put in a window of the loop's, followed when it
//! changes size, and let go of there. Nothing of AppKit's leaves that
//! thread; the host keeps a [`Showing`], whose drop closes it.

use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};

use objc2::{
    MainThreadMarker, ffi, msg_send,
    rc::{Retained, autoreleasepool},
    runtime::{AnyClass, AnyObject, Sel},
    sel,
};
use objc2_app_kit::NSView;
use objc2_audio_toolbox::{AudioUnit, AudioUnitGetProperty, AudioUnitGetPropertyInfo, kAudioUnitProperty_CocoaUI, kAudioUnitScope_Global};
use objc2_core_foundation::{CFRetained, CFString, CFURL};
use objc2_foundation::{NSBundle, NSPoint, NSSize, NSString, NSURL};
use plugin_host::{EditorWindows, ParentWindow, PluginError, Waker};

use crate::{Shown, mac::OwnedUnit};

/// The size a view is asked to be; it answers with its own.
const ASKED: NSSize = NSSize {
    width: 400.0,
    height: 300.0,
};

/// Whether `unit` offers a Cocoa view (with none, the host draws its
/// parameters).
pub(crate) fn has_view(unit: AudioUnit) -> bool {
    view_info_size(unit).is_some()
}

/// The size of `unit`'s view info: its bundle's URL and one class name or more.
fn view_info_size(unit: AudioUnit) -> Option<u32> {
    let mut size = 0u32;
    // SAFETY: a live unit telling the size of its Cocoa view's info into ours.
    let said = unsafe {
        AudioUnitGetPropertyInfo(
            unit,
            kAudioUnitProperty_CocoaUI,
            kAudioUnitScope_Global,
            0,
            &mut size,
            std::ptr::null_mut(),
        )
    };
    (said == 0 && size as usize >= 2 * size_of::<*const c_void>()).then_some(size)
}

/// An editor shown, as its host keeps it. Dropped, its view and window
/// go, at the main loop's next step.
pub(crate) struct Showing {
    gone: Arc<AtomicBool>,
    closed_by_hand: Arc<AtomicBool>,
    wake: Waker,
}

impl Showing {
    /// Whether a person closed its window (its view is gone then).
    pub(crate) fn closed_by_hand(&self) -> bool {
        self.closed_by_hand.load(Ordering::Acquire)
    }
}

impl Drop for Showing {
    fn drop(&mut self) {
        self.gone.store(true, Ordering::Release);
        (self.wake)();
    }
}

/// Show `unit`'s view in a window titled `title`, made by `shown`'s main
/// loop; this waits for the loop, so it's refused on the main thread.
pub(crate) fn show(unit: Arc<OwnedUnit>, title: String, shown: &Shown) -> Result<Showing, PluginError> {
    if MainThreadMarker::new().is_some() {
        // The loop would be waiting for itself.
        return Err(PluginError::NoEditor);
    }
    let gone = Arc::new(AtomicBool::new(false));
    let closed_by_hand = Arc::new(AtomicBool::new(false));
    let (answer, answered) = mpsc::sync_channel(1);
    let windows = Arc::clone(&shown.windows);
    let (gone_there, closed_there) = (Arc::clone(&gone), Arc::clone(&closed_by_hand));
    let wake = shown.main_loop.adopt(Box::new(move || {
        let made = MainThreadMarker::new()
            .ok_or(PluginError::NoEditor)
            .and_then(|main| View::made(main, unit, &title, windows));
        match made {
            Ok(mut view) => {
                let _ = answer.send(Ok(()));
                Box::new(move || view.step(&gone_there, &closed_there))
            }
            Err(error) => {
                let _ = answer.send(Err(error));
                Box::new(|| false)
            }
        }
    }));
    answered.recv().map_err(|_| PluginError::NoEditor)??;
    Ok(Showing {
        gone,
        closed_by_hand,
        wake,
    })
}

/// A view shown, on the main thread.
struct View {
    view: Retained<NSView>,
    window: u64,
    size: (u32, u32),
    windows: Arc<dyn EditorWindows>,
    window_closed: bool,
    /// The view's factory, and the unit it draws: kept until the view goes.
    _factory: Retained<AnyObject>,
    _unit: Arc<OwnedUnit>,
}

impl View {
    fn made(main: MainThreadMarker, unit: Arc<OwnedUnit>, title: &str, windows: Arc<dyn EditorWindows>) -> Result<Self, PluginError> {
        let (factory, view) = view_of(main, unit.0)?;
        let size = size_of_view(&view);
        let made = windows.open(title.to_owned(), size.0, size.1)?;
        let ParentWindow::Cocoa { view: parent } = made.parent else {
            windows.close(made.id);
            return Err(PluginError::NoEditor);
        };
        // SAFETY: the window's content view, an `NSView` made on this thread
        // by the main loop, alive while its window is (until we close it).
        let parent = unsafe { &*(parent as *const NSView) };
        view.setFrameOrigin(NSPoint::new(0.0, 0.0));
        parent.addSubview(&view);
        Ok(Self {
            view,
            window: made.id,
            size,
            windows,
            window_closed: false,
            _factory: factory,
            _unit: unit,
        })
    }

    /// One step of the loop's: whether it's still shown. A view that
    /// changed its size has its window follow.
    fn step(&mut self, gone: &AtomicBool, closed_by_hand: &AtomicBool) -> bool {
        if gone.load(Ordering::Acquire) {
            return false;
        }
        if self.windows.closed().contains(&self.window) {
            self.window_closed = true;
            closed_by_hand.store(true, Ordering::Release);
            return false;
        }
        let size = size_of_view(&self.view);
        if size != self.size {
            self.size = size;
            self.windows.resize(self.window, size.0, size.1);
        }
        true
    }
}

impl Drop for View {
    fn drop(&mut self) {
        // A window a person closed went with its views; ours is still ours.
        if !self.window_closed {
            self.view.removeFromSuperview();
            self.windows.close(self.window);
        }
    }
}

fn size_of_view(view: &NSView) -> (u32, u32) {
    let size = view.frame().size;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to a window's sizes first"
    )]
    let points = |length: f64| length.round().clamp(1.0, 16_384.0) as u32;
    (points(size.width), points(size.height))
}

/// `unit`'s view, made by the factory class its bundle names, and the factory.
fn view_of(_main: MainThreadMarker, unit: AudioUnit) -> Result<(Retained<AnyObject>, Retained<NSView>), PluginError> {
    let size = view_info_size(unit).ok_or(PluginError::NoEditor)?;
    // Its bundle's URL, then its class names: pointers, as many as fit.
    let mut words = vec![std::ptr::null_mut::<c_void>(); size as usize / size_of::<*mut c_void>()];
    let mut got = size;
    // SAFETY: a live unit writing at most `got` bytes into ours, as long.
    let said = unsafe {
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_CocoaUI,
            kAudioUnitScope_Global,
            0,
            NonNull::new_unchecked(words.as_mut_ptr().cast()),
            NonNull::from(&mut got),
        )
    };
    if said != 0 {
        return Err(PluginError::NoEditor);
    }
    let mut words = words.into_iter().take(got as usize / size_of::<*mut c_void>());
    // SAFETY: the info's URL and class names are the caller's to release,
    // each a CF object (or null, where the AU gave none).
    let url = words
        .next()
        .and_then(NonNull::new)
        .map(|url| unsafe { CFRetained::from_raw(url.cast::<CFURL>()) });
    // SAFETY: as above.
    let names: Vec<CFRetained<CFString>> = words
        .filter_map(NonNull::new)
        .map(|name| unsafe { CFRetained::from_raw(name.cast::<CFString>()) })
        .collect();
    let (Some(url), Some(name)) = (url, names.first()) else {
        return Err(PluginError::NoEditor);
    };
    // SAFETY: CFURL and NSURL are toll-free bridged, as CFString and
    // NSString are: the same objects, borrowed while ours are kept.
    let (url, name) = unsafe {
        (
            &*(CFRetained::as_ptr(&url).as_ptr() as *const NSURL),
            &*(CFRetained::as_ptr(name).as_ptr() as *const NSString),
        )
    };
    let class = NSBundle::bundleWithURL(url)
        .and_then(|bundle| bundle.classNamed(name))
        .ok_or(PluginError::NoEditor)?;
    let make = sel!(uiViewForAudioUnit:withSize:);
    if class.instance_method(make).is_none() {
        return Err(PluginError::NoEditor);
    }
    let factory = new_of(class).ok_or(PluginError::NoEditor)?;
    let view = autoreleasepool(|_| {
        // SAFETY: `AUCocoaUIBase`'s method, which the class has, called with
        // its own types; objc_msgSend is called as that function, so a
        // plug-in's own spelling of the AudioUnit type can't be refused.
        unsafe {
            let send: unsafe extern "C-unwind" fn(*mut AnyObject, Sel, AudioUnit, NSSize) -> *mut NSView =
                std::mem::transmute(ffi::objc_msgSend as unsafe extern "C-unwind" fn());
            // The view comes autoreleased: ours, retained.
            Retained::retain(send(Retained::as_ptr(&factory).cast_mut(), make, unit, ASKED))
        }
    });
    Ok((factory, view.ok_or(PluginError::NoEditor)?))
}

/// A new object of `class` (`+new`).
fn new_of(class: &AnyClass) -> Option<Retained<AnyObject>> {
    // SAFETY: `+new` of an NSObject class takes nothing and gives one retained.
    unsafe { msg_send![class, new] }
}
