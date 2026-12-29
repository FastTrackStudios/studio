//! iOS's own sign-in sheet over the app (`ASWebAuthenticationSession`), for
//! the FastTrackStudio account, and a page in Safari. The sheet shares
//! Safari's sign-ins, so a page opened there knows who has just logged in.

use std::cell::RefCell;
use std::sync::mpsc::{Sender, channel};

use dispatch2::DispatchQueue;
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol};
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_foundation::{NSDictionary, NSString, NSURL};
use objc2_ui_kit::{UIApplication, UIWindow};

use crate::machines::account::NO_PAGE;

/// The address the sheet ends at, registered for Session. iOS hands it to
/// the sheet itself, so `Info.plist` names no scheme.
pub const BACK: &str = "app.fasttrackstudio.session://auth/callback";

const CLOSED: &str = "the sign-in page was closed";

define_class!(
    // SAFETY: a plain NSObject subclass with no ivars.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "StudioSignInAnchor"]
    struct Anchor;

    impl Anchor {
        /// The window the sheet is shown over (`ASWebAuthenticationPresentationContextProviding`).
        #[unsafe(method_id(presentationAnchorForWebAuthenticationSession:))]
        fn anchor(&self, _session: &AnyObject) -> Option<Retained<UIWindow>> {
            super::ios_scene::window()
        }
    }

    unsafe impl NSObjectProtocol for Anchor {}
);

// ASWebAuthenticationSession's own framework: nothing else here links it.
#[link(name = "AuthenticationServices", kind = "framework")]
unsafe extern "C" {}

thread_local! {
    // layout:allow(static) the sheet on screen, and what it asks its window of, which it holds weakly (UIKit's main thread)
    static SHOWN: RefCell<Option<(Retained<AnyObject>, Retained<Anchor>)>> = const { RefCell::new(None) };
}

/// Whether this iOS has the sheet: without it nobody is offered a sign-in.
pub fn is_there() -> bool {
    AnyClass::get(c"ASWebAuthenticationSession").is_some()
}

/// Show the account server's `page`, and wait for the person: the address
/// it ended at, one of [`BACK`]'s.
///
/// # Errors
///
/// Closed by the person, or it couldn't be shown.
pub fn show(page: &str) -> Result<String, String> {
    // The main thread shows it: waiting there would be for ever.
    if MainThreadMarker::new().is_some() {
        return Err(NO_PAGE.into());
    }
    let (tell, told) = channel();
    let page = page.to_owned();
    DispatchQueue::main().exec_async(move || {
        if let Err(why) = present(&page, tell.clone()) {
            _ = tell.send(Err(why));
        }
    });
    let ended = told.recv().unwrap_or_else(|_| Err(CLOSED.into()));
    DispatchQueue::main().exec_async(|| SHOWN.with(|kept| drop(kept.borrow_mut().take())));
    ended
}

fn present(page: &str, tell: Sender<Result<String, String>>) -> Result<(), String> {
    let mtm = MainThreadMarker::new().ok_or(NO_PAGE)?;
    let url = NSURL::URLWithString(&NSString::from_str(page)).ok_or(NO_PAGE)?;
    let scheme = BACK.split_once(':').map_or(BACK, |(scheme, _)| scheme);
    let ended = block2::RcBlock::new(move |url: *mut NSURL, _why: *mut AnyObject| {
        // SAFETY: the address it ended at, or nil when it was closed.
        let ended = unsafe { url.as_ref() }.and_then(NSURL::absoluteString);
        _ = tell.send(ended.map(|url| url.to_string()).ok_or_else(|| CLOSED.into()));
    });
    // SAFETY: NSObject's own `init`.
    let anchor: Retained<Anchor> = unsafe { msg_send![Anchor::alloc(mtm), init] };
    // SAFETY: `-[ASWebAuthenticationSession initWithURL:callbackURLScheme:completionHandler:]`,
    // `setPresentationContextProvider:` and `start` as Apple declares them (iOS 12 and 13), on
    // the main thread; the block is copied by it, and the provider kept until it has ended.
    let (session, started): (Retained<AnyObject>, bool) = unsafe {
        let new: Allocated<AnyObject> = msg_send![class!(ASWebAuthenticationSession), alloc];
        let session: Option<Retained<AnyObject>> = msg_send![
            new,
            initWithURL: &*url,
            callbackURLScheme: &*NSString::from_str(scheme),
            completionHandler: &*ended
        ];
        let session = session.ok_or(NO_PAGE)?;
        let () = msg_send![&*session, setPresentationContextProvider: &*anchor];
        let started = msg_send![&*session, start];
        (session, started)
    };
    SHOWN.with(|kept| *kept.borrow_mut() = Some((session, anchor)));
    if started { Ok(()) } else { Err(NO_PAGE.into()) }
}

/// Show `page` in Safari.
///
/// # Errors
///
/// `page` isn't an address.
pub fn open(page: &str) -> Result<(), String> {
    let page = page.to_owned();
    if NSURL::URLWithString(&NSString::from_str(&page)).is_none() {
        return Err("that page has no address".into());
    }
    DispatchQueue::main().exec_async(move || {
        let (Some(mtm), Some(url)) = (MainThreadMarker::new(), NSURL::URLWithString(&NSString::from_str(&page))) else {
            return;
        };
        let app = UIApplication::sharedApplication(mtm);
        let none = NSDictionary::<NSString, AnyObject>::new();
        let told: Option<&block2::Block<dyn Fn(objc2::runtime::Bool)>> = None;
        // SAFETY: `-[UIApplication openURL:options:completionHandler:]` as Apple declares it
        // (iOS 10), on the main thread; its handler may be nil.
        let () = unsafe { msg_send![&*app, openURL: &*url, options: &*none, completionHandler: told] };
    });
    Ok(())
}
