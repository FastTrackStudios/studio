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
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, define_class};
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

    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn will_connect(&self, scene: &UIScene, _session: &UISceneSession, _options: &UISceneConnectionOptions) {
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
