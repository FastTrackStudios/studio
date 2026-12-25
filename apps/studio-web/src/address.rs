//! The address bar says where the page is, and the browser's Back goes back a
//! page: `opening` reads an address, this writes it. A place, a set or a tab
//! moved to is a step of the browser's history; the song shown only changes
//! the step it is on.
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, reason = "only a browser has an address bar"))]

use std::collections::BTreeMap;

use launcher_model::navigation::{Opened, Place, Tab, Where};

/// The query's words that say how the library is reached, not where the page
/// is: kept as it moves. Any other is dropped (a sign-in's code is good once).
const KEPT: [&str; 5] = ["fixture", "org", "follow", "device", "mode"];

/// A tab's word in an address. The lights' FX and Macros have words of their
/// own: the session's and Signal's are called the same.
pub fn word(tab: Tab) -> String {
    match tab {
        Tab::LightFx => "light-fx".to_owned(),
        Tab::LightMacros => "light-macros".to_owned(),
        Tab::LightColours => "light-colours".to_owned(),
        tab => tab.name().to_lowercase(),
    }
}

/// `text` as one segment of a path.
fn encoded(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The address of `at`, for a page now at `path` with `query` (without its
/// `?`). What has no address of its own (a session, a show) is its place's.
pub fn address(at: &Where, path: &str, query: &str) -> String {
    let base = path
        .split('/')
        .find(|segment| !segment.is_empty())
        .filter(|segment| segment.eq_ignore_ascii_case("studio"));
    let mut to = base.map(|base| format!("/{base}")).unwrap_or_default();
    let mut words: Vec<String> = query
        .split('&')
        .filter(|pair| KEPT.contains(&pair.split('=').next().unwrap_or_default()))
        .map(str::to_owned)
        .collect();
    let set = at.stack.iter().rev().find_map(|opened| match opened {
        Opened::Setlist(id) | Opened::Notes(id) => Some(id),
        _ => None,
    });
    match (at.stack.last(), set) {
        (Some(Opened::Realtime), _) => {
            to.push_str("/home");
            words.push("realtime".to_owned());
            words.extend(at.tab.filter(|tab| *tab != Tab::More).map(|tab| format!("tab={}", word(tab))));
        }
        (Some(_), Some(id)) => {
            to.push_str(&format!("/setlists/{}", encoded(&id.0)));
            if let Some(tab) = at.tab.filter(|tab| *tab != Tab::More) {
                to.push_str(&format!("/{}", word(tab)));
            }
            if at.song > 0 {
                words.push(format!("song={}", at.song + 1));
            }
        }
        _ => to.push_str(match at.place {
            Place::Home => "/home",
            Place::Sessions => "/sessions",
            Place::Setlists => "/setlists",
            Place::LightShows => "/shows",
            Place::Rig => "/rig",
        }),
    }
    if !words.is_empty() {
        to.push('?');
        to.push_str(&words.join("&"));
    }
    to
}

/// What a move does to the browser's history: `n`, the step's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// A step more.
    New(usize),
    /// The step it is on, changed.
    Same(usize),
}

/// The places the page has been, by their step of the browser's history: a
/// session or a show has no address, so Back finds it here.
#[derive(Debug, Default)]
pub struct Trail {
    been: BTreeMap<usize, Where>,
    now: usize,
}

impl Trail {
    /// Opened at `at`, on step `now` (a reload keeps the history's own).
    pub fn new(now: usize, at: Where) -> Trail {
        Trail {
            been: BTreeMap::from([(now, at)]),
            now,
        }
    }

    /// The page is at `at` now. None: it was there already.
    pub fn moved(&mut self, at: &Where) -> Option<Step> {
        let was = self.been.get(&self.now);
        let page = |at: &Where| (at.place, at.stack.clone(), at.tab());
        let step = match was {
            Some(was) if page(was) == page(at) => {
                if was.song == at.song {
                    return None;
                }
                Step::Same(self.now)
            }
            _ => {
                self.now += 1;
                // Moved on from a step gone back to: what was ahead is gone.
                self.been.split_off(&self.now);
                Step::New(self.now)
            }
        };
        self.been.insert(self.now, at.clone());
        Some(step)
    }

    /// The browser went to step `n`: where that is, or none (from before a
    /// reload: the address says).
    pub fn gone_to(&mut self, n: usize) -> Option<Where> {
        self.now = n;
        self.been.get(&n).cloned()
    }

    /// Step `now` is `at`, as its address said.
    pub fn found(&mut self, at: Where) {
        self.been.insert(self.now, at);
    }
}

/// The browser's half.
#[cfg(target_arch = "wasm32")]
pub mod bar {
    use wasm_bindgen::prelude::{Closure, JsCast as _, JsValue};

    use super::{Step, Where, address};

    /// The step the browser is on (0: one this page never made).
    pub fn step() -> usize {
        let state = web_sys::window().and_then(|window| window.history().ok()?.state().ok());
        state.and_then(|state| state.as_f64()).map_or(0, |n| n as usize)
    }

    /// `step` made, `at` in the address bar; `kept`: the address stays as it
    /// is (a share link, the demo: it is how the page is reached).
    pub fn show(step: Step, at: &Where, kept: bool) {
        let Some(window) = web_sys::window() else { return };
        let (Ok(history), location) = (window.history(), window.location()) else {
            return;
        };
        let query = location.search().unwrap_or_default();
        let to = (!kept).then(|| address(at, &location.pathname().unwrap_or_default(), query.trim_start_matches('?')));
        // Ignored: a browser that refuses (a sandboxed frame) keeps the old address, nothing else.
        let _ = match step {
            Step::New(n) => history.push_state_with_url(&JsValue::from_f64(n as f64), "", to.as_deref()),
            Step::Same(n) => history.replace_state_with_url(&JsValue::from_f64(n as f64), "", to.as_deref()),
        };
    }

    /// What follows the address's `#`.
    pub fn fragment() -> String {
        let hash = web_sys::window()
            .and_then(|window| window.location().hash().ok())
            .unwrap_or_default();
        hash.trim_start_matches('#').to_owned()
    }

    /// A step more, the address the same but for `fragment` after its `#`.
    pub fn show_fragment(fragment: &str) {
        if let Some(history) = web_sys::window().and_then(|window| window.history().ok()) {
            // Ignored: as in `show`.
            let _ = history.push_state_with_url(&JsValue::NULL, "", Some(&format!("#{fragment}")));
        }
    }

    /// The browser listened to until this is dropped.
    pub struct Gone(Closure<dyn FnMut()>);

    impl Drop for Gone {
        fn drop(&mut self) {
            if let Some(window) = web_sys::window() {
                let _ = window.remove_event_listener_with_callback("popstate", self.0.as_ref().unchecked_ref());
            }
        }
    }

    /// `then` with the step gone to, each time the browser goes back or on.
    #[must_use = "dropped, it listens no more"]
    pub fn on_gone(then: impl Fn(usize) + 'static) -> Gone {
        let gone = Closure::<dyn FnMut()>::new(move || then(step()));
        if let Some(window) = web_sys::window() {
            let _ = window.add_event_listener_with_callback("popstate", gone.as_ref().unchecked_ref());
        }
        Gone(gone)
    }
}

#[cfg(test)]
mod tests {
    use launcher_model::navigation::App;
    use setlist::SetlistId;

    use super::*;
    use crate::opening::parse;

    fn read(address: &str) -> Where {
        let (path, query) = address.split_once('?').unwrap_or((address, ""));
        let opening = parse(path, query).unwrap();
        opening.at(opening.setlist.clone().map(SetlistId))
    }

    #[test]
    fn an_address_written_opens_the_same_page() {
        let set = Where::at(Place::Setlists).push(Opened::Setlist(SetlistId("Sunday / Été".to_owned())));
        for app in [App::Session, App::Ignition] {
            for tab in Opened::Setlist(SetlistId(String::new()))
                .tabs()
                .iter()
                .filter(|tab| **tab != Tab::More)
            {
                let at = set.clone().show_tab(*tab).within(app);
                let back = read(&address(&at, "/home", "fixture")).within(app);
                assert_eq!((back.place, back.tab()), (at.place, at.tab()), "{app:?} {tab:?}");
                assert_eq!(back.stack, at.stack);
            }
        }
        for place in launcher_model::navigation::PLACES {
            assert_eq!(read(&address(&Where::at(place), "/", "")).place, place);
        }
    }

    #[test]
    fn an_address_keeps_how_the_library_is_reached_and_nothing_else() {
        let mut at = Where::at(Place::Setlists).push(Opened::Setlist(SetlistId("a".to_owned())));
        at.song = 2;
        assert_eq!(
            address(&at, "/studio/home", "org=band&code=once&song=9&mode=synced"),
            "/studio/setlists/a?org=band&mode=synced&song=3"
        );
        assert_eq!(read("/setlists/a?song=3").song, 2);
    }

    #[test]
    fn back_goes_a_page_at_a_time_and_a_song_is_no_page() {
        let home = Where::at(Place::Home);
        let sessions = Where::at(Place::Sessions);
        let open = sessions.clone().push(Opened::Session("one".to_owned()));
        let mut trail = Trail::new(0, home.clone());
        assert_eq!(trail.moved(&home), None);
        assert_eq!(trail.moved(&sessions), Some(Step::New(1)));
        assert_eq!(trail.moved(&open), Some(Step::New(2)));
        let song = Where { song: 3, ..open.clone() };
        assert_eq!(trail.moved(&song), Some(Step::Same(2)));
        // Back: the page is set to it, which is no move of its own.
        assert_eq!(trail.gone_to(1), Some(sessions.clone()));
        assert_eq!(trail.moved(&sessions), None);
        // On from there: what was ahead is gone.
        assert_eq!(trail.moved(&home), Some(Step::New(2)));
        assert_eq!(trail.gone_to(3), None);
    }
}
