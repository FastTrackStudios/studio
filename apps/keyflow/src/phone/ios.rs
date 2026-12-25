//! What Keyflow asks of UIKit: the app's scene (which iOS 27 requires of
//! every app, and winit doesn't adopt yet, rust-windowing/winit#4224), files
//! opened with Keyflow or picked, a file shared, and how much of the page
//! the on-screen keyboard covers.
//!
//! The scene is Signal's (`apps/signal/src/ios_scene.rs`), an app being
//! unable to depend on another: `Info.plist` names the delegate,
//! `KeyflowSceneDelegate`, and winit's window is given the app's scene as
//! soon as both exist, whichever comes second. The three go to
//! `window-scene-ios` (docs/apps.md) with the crate extraction.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{ClassType, MainThreadMarker, MainThreadOnly, class, define_class, msg_send, sel};
use objc2_foundation::{NSArray, NSItemProvider, NSNotification, NSNotificationCenter, NSSet, NSString, NSURL};
use objc2_ui_kit::{
    UIActivityViewController, UIApplication, UICoordinateSpace, UIDocumentPickerDelegate, UIDocumentPickerViewController,
    UIKeyboardFrameEndUserInfoKey, UIKeyboardWillChangeFrameNotification, UIOpenURLContext, UIPasteConfiguration,
    UIPasteConfigurationSupporting, UIPasteControl, UIPasteControlConfiguration, UIResponder, UIScene, UISceneConnectionOptions,
    UISceneDelegate, UISceneSession, UIView, UIViewController, UIWindow, UIWindowScene, UIWindowSceneDelegate,
};

use super::Arrival;

define_class!(
    // SAFETY: a plain UIResponder subclass: nothing of UIResponder's is
    // overridden, and there are no ivars to initialise.
    #[unsafe(super(UIResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeyflowSceneDelegate"]
    struct SceneDelegate;

    impl SceneDelegate {
        /// UIKit's word that the keyboard comes, goes or changes its height.
        #[unsafe(method(keyboardMoved:))]
        fn keyboard_moved(&self, said: &NSNotification) {
            keyboard_moved(said);
        }
    }

    unsafe impl NSObjectProtocol for SceneDelegate {}

    unsafe impl UISceneDelegate for SceneDelegate {
        #[unsafe(method(scene:willConnectToSession:options:))]
        fn will_connect(&self, scene: &UIScene, _session: &UISceneSession, options: &UISceneConnectionOptions) {
            // SAFETY: `keyboardMoved:` is this class's, and takes the notification.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserver_selector_name_object(
                    self,
                    sel!(keyboardMoved:),
                    Some(UIKeyboardWillChangeFrameNotification),
                    None,
                );
            }
            attach(MainThreadMarker::from(scene));
            // Launched by a file: nil when it wasn't, whatever the header says.
            // SAFETY: the property as Apple declares it, but for that.
            let urls: Option<Retained<NSSet<UIOpenURLContext>>> = unsafe { msg_send![options, URLContexts] };
            if let Some(urls) = urls {
                opened(&urls);
            }
        }

        #[unsafe(method(sceneDidBecomeActive:))]
        fn did_become_active(&self, scene: &UIScene) {
            attach(MainThreadMarker::from(scene));
        }

        #[unsafe(method(sceneWillEnterForeground:))]
        fn will_enter_foreground(&self, _scene: &UIScene) {
            super::front(true);
        }

        #[unsafe(method(sceneDidEnterBackground:))]
        fn did_enter_background(&self, _scene: &UIScene) {
            super::front(false);
        }

        #[unsafe(method(scene:openURLContexts:))]
        fn open_urls(&self, _scene: &UIScene, urls: &NSSet<UIOpenURLContext>) {
            opened(urls);
        }
    }

    unsafe impl UIWindowSceneDelegate for SceneDelegate {}
);

define_class!(
    // SAFETY: a plain NSObject subclass with no ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeyflowPickerDelegate"]
    struct PickerDelegate;

    unsafe impl NSObjectProtocol for PickerDelegate {}

    unsafe impl UIDocumentPickerDelegate for PickerDelegate {
        #[unsafe(method(documentPicker:didPickDocumentsAtURLs:))]
        fn picked(&self, _picker: &UIDocumentPickerViewController, urls: &NSArray<NSURL>) {
            super::arrived(urls.iter().filter_map(|url| read(&url)).collect());
        }
    }
);

define_class!(
    // SAFETY: a plain UIResponder subclass with no ivars; the one method
    // overridden is UIResponder's to override.
    #[unsafe(super(UIResponder))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeyflowPasteTarget"]
    struct PasteTarget;

    impl PasteTarget {
        /// The paste button was pressed: the text it hands over, told to [`super::pastes`].
        #[unsafe(method(pasteItemProviders:))]
        fn paste(&self, providers: &NSArray<NSItemProvider>) {
            for provider in providers {
                let told = block2::RcBlock::new(|text: *mut NSString, _why: *mut AnyObject| {
                    // SAFETY: the string asked for, or nil.
                    if let Some(text) = unsafe { text.as_ref() } {
                        super::pasted(text.to_string());
                    }
                });
                // SAFETY: as Apple declares it (iOS 11); NSString is a class a provider reads.
                let _: Option<Retained<AnyObject>> =
                    unsafe { msg_send![&provider, loadObjectOfClass: NSString::class(), completionHandler: &*told] };
            }
        }
    }

    unsafe impl NSObjectProtocol for PasteTarget {}
);

define_class!(
    // SAFETY: a plain NSObject subclass with no ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "KeyflowSignInAnchor"]
    struct SignInAnchor;

    impl SignInAnchor {
        /// The window the sign-in sheet is shown over (`ASWebAuthenticationPresentationContextProviding`).
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, _session: &AnyObject) -> Option<Retained<UIWindow>> {
            window()
        }
    }

    unsafe impl NSObjectProtocol for SignInAnchor {}
);

// ASWebAuthenticationSession's own framework: nothing else here links it.
#[link(name = "AuthenticationServices", kind = "framework")]
unsafe extern "C" {}

thread_local! {
    // layout:allow(static) the sign-in sheet on screen, and what it asks its window of, which it holds weakly (UIKit's main thread)
    static SIGNING_IN: RefCell<Option<(Retained<AnyObject>, Retained<SignInAnchor>)>> = const { RefCell::new(None) };
    // layout:allow(static) the paste button on screen, and its target, which it holds weakly (UIKit's main thread)
    static PASTING: RefCell<Option<(Retained<UIPasteControl>, Retained<PasteTarget>)>> = const { RefCell::new(None) };
    // layout:allow(static) winit's window, once the app's root has handed it over (UIKit's main thread)
    static WINDOW: RefCell<Option<Retained<UIWindow>>> = const { RefCell::new(None) };
    // layout:allow(static) the picker's delegate, which the picker holds weakly (UIKit's main thread)
    static PICKING: RefCell<Option<Retained<PickerDelegate>>> = const { RefCell::new(None) };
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
    WINDOW.with(|kept| *kept.borrow_mut() = Some(window));
    attach(mtm);
}

fn window() -> Option<Retained<UIWindow>> {
    WINDOW.with(|kept| kept.borrow().clone())
}

/// Give winit's window the app's window scene, filling it, when both exist
/// and it has none yet.
fn attach(mtm: MainThreadMarker) {
    let Some(window) = window() else { return };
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
    window.setFrame(UICoordinateSpace::bounds(&*scene.coordinateSpace()));
    window.makeKeyAndVisible();
    if let Some(root) = window.rootViewController() {
        root.setNeedsUpdateOfScreenEdgesDeferringSystemGestures();
        root.setNeedsUpdateOfHomeIndicatorAutoHidden();
    }
    tracing::info!(ios.scene = "adopted", "ios: winit's window joined the scene");
}

/// How much of the page the keyboard covers: from its top to the page's
/// foot, which is over the home indicator.
fn keyboard_moved(said: &NSNotification) {
    let Some(window) = window() else { return };
    // SAFETY: the key is UIKit's own constant.
    let key: &NSString = unsafe { UIKeyboardFrameEndUserInfoKey };
    let Some(end) = said.userInfo().and_then(|info| info.objectForKey(key)) else {
        return;
    };
    // SAFETY: UIKit's value for this key is an NSValue of a CGRect, in the screen's space.
    let end: objc2_foundation::NSRect = unsafe { msg_send![&*end, CGRectValue] };
    // SAFETY: from no window: from the screen's space, on the main thread.
    let end: objc2_foundation::NSRect = unsafe { msg_send![&*window, convertRect: end, fromWindow: None::<&UIWindow>] };
    let foot = window.bounds().size.height - window.safeAreaInsets().bottom;
    // One undocked or floating (an iPad's) covers no whole strip of the foot.
    let docked = end.size.width >= window.bounds().size.width - 1.0;
    let covers = if docked { (foot - end.origin.y).max(0.0) } else { 0.0 };
    super::keyboard(covers);
}

/// The files Keyflow was opened with.
fn opened(urls: &NSSet<UIOpenURLContext>) {
    super::arrived(urls.iter().filter_map(|context| read(&context.URL())).collect());
}

/// The file at `url`, read while iOS lets the app at it. A copy iOS made for
/// the app (Documents/Inbox) is taken away once it's read.
fn read(url: &NSURL) -> Option<Arrival> {
    if !url.isFileURL() {
        return None;
    }
    let path = PathBuf::from(url.path()?.to_string());
    // SAFETY: balanced below; false for a file that needs no asking.
    let asked = unsafe { url.startAccessingSecurityScopedResource() };
    let arrival = Arrival::read(&path);
    if asked {
        // SAFETY: it was started above.
        unsafe { url.stopAccessingSecurityScopedResource() };
    }
    if path.parent().is_some_and(|folder| folder.ends_with("Documents/Inbox")) && arrival.read.is_ok() {
        // Left there, it is only a copy no one sees.
        let _ = std::fs::remove_file(&path);
    }
    Some(arrival)
}

/// The view controller to show another over.
fn root() -> Option<(Retained<UIWindow>, Retained<UIViewController>, MainThreadMarker)> {
    let (window, mtm) = (window()?, MainThreadMarker::new()?);
    let root = window.rootViewController()?;
    Some((window, root, mtm))
}

/// Import: iOS's own file picker, what's picked told to [`super::arrivals`].
pub fn pick() {
    let Some((_, root, mtm)) = root() else { return };
    // SAFETY: `+[UTType typeWithIdentifier:]` and `-[UIDocumentPickerViewController
    // initForOpeningContentTypes:asCopy:]` as Apple declares them (iOS 14): any
    // file, since a chart may have an ending iOS knows nothing of; one that isn't a chart is said on Home.
    let picker: Option<Retained<UIDocumentPickerViewController>> = unsafe {
        let any: Option<Retained<AnyObject>> = msg_send![class!(UTType), typeWithIdentifier: &*NSString::from_str("public.item")];
        let Some(any) = any else { return };
        let types = NSArray::from_retained_slice(&[any]);
        msg_send![UIDocumentPickerViewController::alloc(mtm), initForOpeningContentTypes: &*types, asCopy: true]
    };
    let Some(picker) = picker else { return };
    // SAFETY: NSObject's own `init`.
    let delegate: Retained<PickerDelegate> = unsafe { msg_send![PickerDelegate::alloc(mtm), init] };
    picker.setAllowsMultipleSelection(true);
    picker.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    PICKING.with(|kept| *kept.borrow_mut() = Some(delegate));
    root.presentViewController_animated_completion(&picker, true, None);
}

/// `text` put on the clipboard: whether it is there.
pub fn copy(text: &str) -> bool {
    if MainThreadMarker::new().is_none() {
        return false;
    }
    // SAFETY: `+[UIPasteboard generalPasteboard]`, and its `string` set, as Apple declares them.
    unsafe {
        let board: Option<Retained<AnyObject>> = msg_send![class!(UIPasteboard), generalPasteboard];
        let Some(board) = board else { return false };
        let () = msg_send![&*board, setString: &*NSString::from_str(text)];
    }
    true
}

/// iOS's own paste button over this rectangle of the page, or gone: pressing
/// it is the only way to the clipboard that iOS doesn't stop to ask about.
pub fn paste_button(at: Option<[f64; 4]>) {
    let Some([left, top, width, height]) = at else {
        if let Some((button, _)) = PASTING.with(|kept| kept.borrow_mut().take()) {
            button.removeFromSuperview();
        }
        return;
    };
    let Some((window, root, mtm)) = root() else { return };
    let Some(view) = root.view() else { return };
    // The page is laid out inside the safe area.
    let inset = window.safeAreaInsets();
    let frame = objc2_foundation::NSRect::new(
        objc2_foundation::NSPoint::new(left + inset.left, top + inset.top),
        objc2_foundation::NSSize::new(width, height),
    );
    let there = PASTING.with(|kept| kept.borrow().as_ref().map(|(button, _)| button.clone()));
    if let Some(button) = there {
        button.setFrame(frame);
        return;
    }
    let look = UIPasteControlConfiguration::new(mtm);
    look.setCornerRadius(10.0);
    // SAFETY: UIResponder's own `init`, and its paste configuration: plain text.
    let target: Retained<PasteTarget> = unsafe { msg_send![PasteTarget::alloc(mtm), init] };
    let text = NSArray::from_retained_slice(&[NSString::from_str("public.text")]);
    let takes = UIPasteConfiguration::initWithAcceptableTypeIdentifiers(UIPasteConfiguration::alloc(mtm), &text);
    target.setPasteConfiguration(Some(&takes));
    let button = UIPasteControl::initWithConfiguration(UIPasteControl::alloc(mtm), &look);
    // SAFETY: the target is a UIResponder, which every paste target may be.
    let () = unsafe { msg_send![&button, setTarget: &*target] };
    button.setFrame(frame);
    view.addSubview(&button);
    PASTING.with(|kept| *kept.borrow_mut() = Some((button, target)));
}

/// The address the sign-in sheet ends at, registered for Drive's client. iOS
/// hands it to the sheet itself, so `Info.plist` names no scheme.
pub const SIGNED_IN: &str = "app.fasttrackstudio.drive://auth/callback";

/// iOS's own sign-in sheet over the app, on the issuer's `page`: the address
/// it ended at, one of [`SIGNED_IN`]'s.
///
/// # Errors
///
/// Closed by the person, or it couldn't be shown.
pub async fn sign_in(page: String) -> Result<String, String> {
    let (tell, told) = futures_channel::oneshot::channel();
    let tell = std::cell::Cell::new(Some(tell));
    let ended = block2::RcBlock::new(move |url: *mut NSURL, _why: *mut AnyObject| {
        // SAFETY: the address it ended at, or nil when it was closed.
        let ended = unsafe { url.as_ref() }.and_then(NSURL::absoluteString).map(|url| url.to_string());
        if let Some(tell) = tell.take() {
            let _ = tell.send(ended);
        }
    });
    show_sign_in(&page, &ended)?;
    let ended = told.await;
    SIGNING_IN.with(|kept| kept.borrow_mut().take());
    ended.ok().flatten().ok_or_else(|| "the sign-in page was closed".to_owned())
}

fn show_sign_in(page: &str, ended: &block2::RcBlock<dyn Fn(*mut NSURL, *mut AnyObject)>) -> Result<(), String> {
    const CANT: &str = "the sign-in page couldn't be shown";
    let mtm = MainThreadMarker::new().ok_or(CANT)?;
    let url = NSURL::URLWithString(&NSString::from_str(page)).ok_or(CANT)?;
    let scheme = SIGNED_IN.split_once(':').map_or(SIGNED_IN, |(scheme, _)| scheme);
    // SAFETY: NSObject's own `init`.
    let anchor: Retained<SignInAnchor> = unsafe { msg_send![SignInAnchor::alloc(mtm), init] };
    // SAFETY: `-[ASWebAuthenticationSession initWithURL:callbackURLScheme:completionHandler:]`,
    // `setPresentationContextProvider:` and `start` as Apple declares them (iOS 12 and 13), on
    // the main thread; the block is copied by it, and the provider kept until it has ended.
    let (session, started): (Retained<AnyObject>, bool) = unsafe {
        let new: objc2::rc::Allocated<AnyObject> = msg_send![class!(ASWebAuthenticationSession), alloc];
        let session: Option<Retained<AnyObject>> = msg_send![
            new,
            initWithURL: &*url,
            callbackURLScheme: &*NSString::from_str(scheme),
            completionHandler: &**ended
        ];
        let session = session.ok_or(CANT)?;
        let () = msg_send![&*session, setPresentationContextProvider: &*anchor];
        let started = msg_send![&*session, start];
        (session, started)
    };
    SIGNING_IN.with(|kept| *kept.borrow_mut() = Some((session, anchor)));
    if started { Ok(()) } else { Err(CANT.to_owned()) }
}

/// iOS's share sheet for the file at `path`: print it, save it to Files, send it.
pub fn share(path: &Path) {
    let Some((window, root, mtm)) = root() else { return };
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let items: Retained<NSArray> = NSArray::from_retained_slice(&[Retained::<AnyObject>::from(url)]);
    // SAFETY: a file's URL is an item the sheet takes.
    let sheet = unsafe {
        UIActivityViewController::initWithActivityItems_applicationActivities(UIActivityViewController::alloc(mtm), &items, None)
    };
    // An iPad shows it as a popover, which must say where it comes from.
    if let Some(popover) = sheet.popoverPresentationController() {
        let bounds = window.bounds();
        popover.setSourceView(root.view().as_deref());
        popover.setSourceRect(objc2_foundation::NSRect::new(
            objc2_foundation::NSPoint::new(bounds.size.width / 2.0, 60.0),
            objc2_foundation::NSSize::new(1.0, 1.0),
        ));
    }
    root.presentViewController_animated_completion(&sheet, true, None);
}
