//! `/listen#…`: the page a listen link opens. Whoever has the link presses
//! once and hears that computer's finished mix; there's nothing else on it,
//! and nothing it could say to anyone (`listen-link`).
//!
//! The link stands after the `#`, so no server is sent it, and this page
//! sends it nowhere either.

use listen_link::{Invitation, NotALink};

/// Whether `path` is this page's.
pub fn is_asked(path: &str) -> bool {
    path.trim_end_matches('/').rsplit('/').next() == Some("listen")
}

/// How it goes, as the page says it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Going {
    /// Nothing is asked for yet.
    #[default]
    Quiet,
    Calling,
    /// Called for a while: a link that ended before has nobody to say so.
    Nobody,
    /// The browser waits for another press.
    Muted,
    /// Heard, this many tenths of a second after it's played.
    Heard(Option<u64>),
    /// The song the link is for isn't open there now.
    Waiting,
    /// It was heard, and isn't now.
    Lost,
    Full,
    WrongPassword,
    Over,
    /// This browser can't play it, or can't call anyone: why.
    Cannot(String),
}

impl Going {
    /// The words for it.
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Going::Quiet => "Someone shares what they hear with you.".into(),
            Going::Calling => "Calling…".into(),
            Going::Nobody => "Nobody answers: the link may have ended, or Session isn't open there. It's tried again by itself.".into(),
            Going::Muted => "Press again to hear it.".into(),
            Going::Heard(None) => "You're listening.".into(),
            Going::Heard(Some(tenths)) => format!("You're listening, {}.{} s behind.", tenths / 10, tenths % 10),
            Going::Waiting => "Waiting for the song. It's heard as soon as it's back.".into(),
            Going::Lost => "The line dropped. It's tried again by itself.".into(),
            Going::Full => "As many people are listening as can. It's tried again by itself.".into(),
            Going::WrongPassword => "That isn't the password.".into(),
            Going::Over => "This link has ended. Ask for a new one.".into(),
            Going::Cannot(why) => why.clone(),
        }
    }

    /// Whether pressing again stops it.
    #[must_use]
    pub fn goes_on(&self) -> bool {
        matches!(
            self,
            Going::Calling | Going::Nobody | Going::Muted | Going::Heard(_) | Going::Waiting | Going::Lost | Going::Full
        )
    }
}

/// What a page with `link` after its `#` begins with.
///
/// # Errors
///
/// [`NotALink`].
pub fn read(link: &str) -> Result<Invitation, NotALink> {
    Invitation::read(link)
}

#[cfg(target_arch = "wasm32")]
pub use page::Page;

#[cfg(target_arch = "wasm32")]
mod page {
    use std::rc::Rc;
    use std::time::Duration;

    use dioxus::prelude::*;
    use studio_web_assembly::elsewhere::{Guest, Refused, after};
    use wasm_bindgen::{JsCast as _, closure::Closure};

    use super::{Going, read};

    const STYLE: &str = include_str!("listen.css");

    /// How often it's looked how things go, and how many looks without a sound
    /// are too many: about fifteen seconds.
    const LOOKS: Duration = Duration::from_millis(200);
    const PATIENCE: u32 = 75;

    /// How it goes with `guest`, who asked for it: `was_heard` once it was, and
    /// `silent` for so many looks.
    fn how(guest: &Guest, was_heard: &mut bool, silent: u32) -> Going {
        let told = guest.told();
        match told.refused {
            Some(Refused::NotLetIn) => return Going::WrongPassword,
            Some(Refused::Over) => return Going::Over,
            Some(Refused::Full) => return Going::Full,
            None => {}
        }
        if told.cannot {
            return Going::Cannot(format!("This browser can't play {} Hz.", told.rate));
        }
        if !told.sounds {
            return match (silent > PATIENCE, *was_heard) {
                (true, _) => Going::Nobody,
                (false, true) => Going::Lost,
                (false, false) => Going::Calling,
            };
        }
        if guest.sounds() == Some(false) {
            return Going::Muted;
        }
        *was_heard = true;
        if told.is_still {
            return Going::Waiting;
        }
        Going::Heard(told.delay.map(|delay| delay.as_millis() as u64 / 100))
    }

    #[component]
    pub fn Page() -> Element {
        let link = use_hook(|| {
            web_sys::window()
                .and_then(|window| window.location().hash().ok())
                .unwrap_or_default()
        });
        // Another link pasted over this one changes only what's after the `#`,
        // which by itself loads nothing.
        use_hook(|| {
            let reload = Closure::<dyn Fn()>::new(|| {
                if let Some(window) = web_sys::window() {
                    let _: Result<(), _> = window.location().reload();
                }
            });
            if let Some(window) = web_sys::window() {
                window.set_onhashchange(Some(reload.as_ref().unchecked_ref()));
            }
            // For as long as the page is there.
            reload.forget();
        });
        let invitation = use_hook(|| read(&link));
        let guest = use_signal(|| None::<Rc<Guest>>);
        let going = use_signal(Going::default);
        let mut typed = use_signal(String::new);
        use_hook(|| {
            let (mut guest, mut going) = (guest, going);
            if invitation.is_err() {
                return;
            }
            spawn(async move {
                match Guest::ready(crate::engine::engine_base()).await {
                    Ok(ready) => guest.set(Some(Rc::new(ready))),
                    Err(why) => going.set(Going::Cannot(format!("This browser can't listen: {why}"))),
                }
                let (mut was_heard, mut silent) = (false, 0);
                loop {
                    after(LOOKS).await;
                    if !going.peek().goes_on() {
                        (was_heard, silent) = (false, 0);
                        continue;
                    }
                    let Some(guest) = guest.peek().clone() else { continue };
                    let now = how(&guest, &mut was_heard, silent);
                    silent = if matches!(now, Going::Calling | Going::Lost | Going::Nobody) {
                        silent + 1
                    } else {
                        0
                    };
                    if !now.goes_on() {
                        guest.stop();
                    }
                    if *going.peek() != now {
                        going.set(now);
                    }
                }
            });
        });
        let Ok(invitation) = invitation else {
            return rsx! {
                style { {STYLE} }
                main { class: "listen", "data-listen": "not-a-link",
                    h1 { "Session" }
                    p { role: "alert", "This link isn't whole. Copy all of it, or ask for a new one." }
                }
            };
        };
        let asks = invitation.asks_password;
        // In the press itself: the loudspeaker opens now or never.
        let press = use_callback(move |()| {
            let Some(guest) = guest.peek().clone() else { return };
            let mut going = going;
            let now = going.peek().clone();
            if now.goes_on() && now != Going::Muted {
                guest.stop();
                return going.set(Going::Quiet);
            }
            // The press itself lets a page that was muted sound.
            if now == Going::Muted {
                return;
            }
            going.set(match guest.listen(&invitation, typed.peek().trim()) {
                Ok(()) => Going::Calling,
                Err(why) => Going::Cannot(why),
            });
        });
        let now = going();
        let on = now.goes_on();
        rsx! {
            style { {STYLE} }
            main { class: "listen", "data-listen": if on { "on" } else { "off" },
                h1 { "Session" }
                if asks && !on && now != Going::Over {
                    label { "This link asks for a password"
                        input { r#type: "password", "data-listen-password": "", autocomplete: "off", value: "{typed}",
                            oninput: move |event| typed.set(event.value()),
                            onkeydown: move |event| if event.key() == Key::Named(NamedKey::Enter) { press.call(()) },
                        }
                    }
                }
                if now != Going::Over {
                    button { "data-listen-go": "", disabled: guest.read().is_none(), onclick: move |_| press.call(()),
                        if now == Going::Muted { "Listen" } else if on { "Stop" } else { "Listen" }
                    }
                }
                p { role: "status", "data-listen-says": "", "{now.words()}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_links_page_is_told_from_the_apps_own() {
        for path in ["/listen", "/listen/", "/studio/listen"] {
            assert!(is_asked(path), "{path}");
        }
        for path in ["/", "/home", "/listening", "/setlists/listen/chart", ""] {
            assert!(!is_asked(path), "{path}");
        }
    }

    #[test]
    fn it_says_what_happens_and_only_stops_what_goes_on() {
        assert_eq!(Going::Heard(Some(16)).words(), "You're listening, 1.6 s behind.");
        for stopped in [Going::Quiet, Going::Over, Going::WrongPassword, Going::Cannot("no".into())] {
            assert!(!stopped.goes_on(), "{stopped:?}");
        }
        for on in [
            Going::Calling,
            Going::Nobody,
            Going::Muted,
            Going::Heard(None),
            Going::Waiting,
            Going::Lost,
            Going::Full,
        ] {
            assert!(on.goes_on(), "{on:?}");
        }
    }

    #[test]
    fn half_a_link_is_said_to_be_one() {
        assert_eq!(read("#AQID"), Err(NotALink));
        assert_eq!(read(""), Err(NotALink));
    }
}
