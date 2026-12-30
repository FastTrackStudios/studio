//! The UIScene lifecycle, which iOS 27 requires of every app: old Studio's
//! `studio-shell::ios_scene`, ported (its links, pasteboard and orientation
//! left out: nothing here uses them).
//!
//! An app built with the iOS 27 SDK that does not adopt scenes is stopped at
//! launch (`_UIApplicationEvaluateRuntimeIssueForNoSceneLifecycleAdoption`
//! traps). winit, what Blitz draws into, does not adopt them yet
//! (rust-windowing/winit#4224): it makes its `UIWindow` the pre-scene way,
//! and a window with no scene is never shown.
//!
//! So the app adopts them itself: `Info.plist` names this delegate,
//! `StudioSceneDelegate`, for the application role (Dioxus.toml's `[ios.plist]` writes
//! it), and winit's window is given the app's scene, sized to it and made
//! key, as soon as both exist, whichever comes second: the scene
//! connecting (the delegate) or the window being made ([`window_created`],
//! from the app's root, with winit's view). winit goes on driving it.

use std::cell::RefCell;
use std::ffi::c_void;
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::NSObjectProtocol;
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_foundation::{NSNotification, NSNotificationCenter, NSRect};
use objc2_ui_kit::{
    UIApplication, UIResponder, UIScene, UISceneConnectionOptions, UISceneDelegate, UISceneSession, UIView, UIWindow, UIWindowScene,
    UIWindowSceneDelegate,
};

define_class!(
    // SAFETY: a plain UIResponder subclass: nothing of UIResponder's is
    // overridden, and there are no ivars to initialise.
    #[unsafe(super(UIResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "StudioSceneDelegate"]
    struct SceneDelegate;

    impl SceneDelegate {
        #[unsafe(method(keyboardMoved:))]
        fn keyboard_moved(&self, note: &NSNotification) {
            keyboard_moved(note);
        }
    }

    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn will_connect(&self, scene: &UIScene, _session: &UISceneSession, _options: &UISceneConnectionOptions) {
            // SAFETY: the selector above takes one notification, on UIKit's main thread.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    self, sel!(keyboardMoved:), Some(objc2_ui_kit::UIKeyboardWillChangeFrameNotification), None,
                );
            }
            attach(MainThreadMarker::from(scene));
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn did_become_active(&self, scene: &UIScene) {
            attach(MainThreadMarker::from(scene));
        }
    }

    unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

thread_local! {
    // layout:allow(static) winit's window, once the app's root has handed it over (UIKit's main thread)
    static WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
}

/// Register the delegate class with the runtime, before UIKit looks it up
/// by the name `Info.plist` gives.
pub fn register() {
    let _ = SceneDelegate::class();
}

/// winit's window has been made: `ui_view` is its view (the raw window
/// handle's). Kept, and given the scene if it is connected already.
pub fn window_created(ui_view: NonNull<c_void>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: a UiKit raw window handle's `ui_view` is a live `UIView`, and
    // this runs on the main thread, where UIKit objects live.
    let view: &UIView = unsafe { ui_view.cast::<UIView>().as_ref() };
    let Some(window) = view.window() else { return };
    WINDOW.with(|w| *w.borrow_mut() = Some(window));
    attach(mtm);
}

/// winit's window, on the main thread, once it's there.
pub(super) fn window() -> Option<Retained<UIWindow>> {
    WINDOW.with(|kept| kept.borrow().clone())
}

/// Give winit's window the app's window scene, filling it, when both exist
/// and it has none yet.
fn attach(mtm: MainThreadMarker) {
    let Some(window) = WINDOW.with(|w| w.borrow().clone()) else {
        return;
    };
    if window.windowScene().is_some() {
        return;
    }
    let scenes = UIApplication::sharedApplication(mtm).connectedScenes();
    let Some(scene) = scenes.iter().find_map(|scene| scene.downcast::<UIWindowScene>().ok()) else {
        return;
    };
    window.setWindowScene(Some(&scene));
    // The scene's own bounds, not its screen's (an iPad's scene need not
    // fill the screen).
    window.setFrame(objc2_ui_kit::UICoordinateSpace::bounds(&*scene.coordinateSpace()));
    window.makeKeyAndVisible();
    if let Some(root) = window.rootViewController() {
        root.setNeedsUpdateOfScreenEdgesDeferringSystemGestures();
        root.setNeedsUpdateOfHomeIndicatorAutoHidden();
    }
    tracing::info!(ios.scene = "adopted", "ios: winit's window joined the scene");
}

type Motion = (f64, f64, isize);

// layout:allow(static) the last keyboard frame, including one sent before the first draw
static KEYBOARD: std::sync::LazyLock<tokio::sync::watch::Sender<Motion>> =
    std::sync::LazyLock::new(|| tokio::sync::watch::channel((0., 0., 0)).0);

fn keyboard_moved(note: &NSNotification) {
    let (Some(window), Some(info)) = (window(), note.userInfo()) else {
        return;
    };
    // SAFETY: UIKit supplies the end frame as NSValue(CGRect) in screen coordinates,
    // and the animation's seconds and curve as NSNumbers.
    let (frame, duration, curve) = unsafe {
        let Some(value) = info.objectForKey(objc2_ui_kit::UIKeyboardFrameEndUserInfoKey) else {
            return;
        };
        let rect: NSRect = msg_send![&*value, CGRectValue];
        let frame: NSRect = msg_send![&*window, convertRect: rect, fromWindow: None::<&UIWindow>];
        let duration = info
            .objectForKey(objc2_ui_kit::UIKeyboardAnimationDurationUserInfoKey)
            .map_or(0.0, |n| msg_send![&*n, doubleValue]);
        let curve = info
            .objectForKey(objc2_ui_kit::UIKeyboardAnimationCurveUserInfoKey)
            .map_or(0, |n| msg_send![&*n, integerValue]);
        (frame, duration, curve)
    };
    let size = window.bounds().size;
    let covered = super::covered(
        (size.width, size.height),
        (frame.origin.x, frame.origin.y, frame.size.width, frame.size.height),
    );
    KEYBOARD.send_replace((covered, duration, curve));
}

/// Follow changes only while the keyboard moves. A new frame interrupts a
/// transition at its current height, including during rotation.
pub(super) fn use_keyboard() -> f64 {
    use dioxus::prelude::*;
    let mut height = use_signal(|| KEYBOARD.borrow().0);
    use_future(move || async move {
        let mut frames = KEYBOARD.subscribe();
        loop {
            let (end, seconds, curve) = *frames.borrow_and_update();
            let start = *height.peek();
            let began = std::time::Instant::now();
            while start != end && !frames.has_changed().unwrap_or(false) {
                let elapsed = began.elapsed().as_secs_f64();
                if elapsed >= seconds {
                    height.set(end);
                    break;
                }
                let t = elapsed / seconds;
                let part = match curve {
                    1 => t * t,
                    2 => t * (2. - t),
                    3 => t,
                    _ => t * t * (3. - 2. * t),
                };
                height.set(start + (end - start) * part);
                futures_timer::Delay::new(std::time::Duration::from_millis(16)).await;
            }
            if frames.changed().await.is_err() {
                break;
            }
        }
    });
    height()
}
