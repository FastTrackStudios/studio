//! Where the page opens: Home, or what its URL asks for. studio-ios's
//! launch arguments as query words (`?setlist=Sunday Morning&tab=chart&song=2`),
//! plus how the library is reached: a share link (`/s/<org>/<token>`, or
//! `?share=<org>/<token>`), an organization (`?org=`), the made-up library
//! (`?fixture`), and another device to follow (`?follow=wss://…`).
//!
//! The path is the app's routes, written back as the page moves (`address`):
//! `/home` is the app's home, the view it opens on with no words at all (the
//! first setlist's Overview when there is one, else Home); a place by its name
//! (`/sessions`, `/setlists`, `/shows`, `/rig`) opens that place, `/setlists/<id>` a
//! setlist (by id or name) and `/setlists/<id>/<tab>` its tab. Any other path
//! opens the home view. `/` itself is a domain's landing page, which never loads
//! the app, so nothing here sends anyone to it.

use launcher_model::navigation::{Opened, Place, Tab, Where};
use setlist::SetlistId;

/// What the URL asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    pub place: Option<Place>,
    /// A setlist, by name.
    pub setlist: Option<String>,
    pub tab: Option<Tab>,
    /// The song Chart and Lyrics show, from 1.
    pub song: Option<usize>,
    pub realtime: bool,
    /// A share link: its org and token.
    pub share: Option<(String, String)>,
    /// An organization, by id or name (else the first).
    pub org: Option<String>,
    /// The made-up library, whatever the deploy says.
    pub fixture: bool,
    /// The device playing the set, followed: its show link's WebSocket URL.
    pub follow: Option<String>,
    /// The relay an agent reaches this page through, when its owner lets
    /// agents in (`?device=ws://…`; else the deploy's `config.json`).
    pub device: Option<String>,
    /// How much engine this page starts with (`?mode=synced|follow|full`;
    /// Control: none), until the Session page's switch says otherwise.
    pub mode: launcher_model::device_mode::Mode,
    /// `/demo`: the public demo, a live sandbox with no sign-in (src/demo.rs).
    /// It takes nothing from the address that names another library, another
    /// machine or a way out: no share, org, fixture, follow or device.
    pub demo: bool,
    /// `/auth/callback`: the issuer coming back from a sign-in, for the
    /// Launcher to read (never Signal's rig-first page).
    pub callback: bool,
}

impl Default for Opening {
    fn default() -> Opening {
        Opening {
            place: None,
            setlist: None,
            tab: None,
            song: None,
            realtime: false,
            share: None,
            org: None,
            fixture: false,
            follow: None,
            device: None,
            callback: false,
            // A page opens hearing nothing: listening is a choice.
            mode: launcher_model::device_mode::Mode::Control,
            demo: false,
        }
    }
}

/// Whether `path` is the public demo's (`/demo`, `/demo/…`): only the apps on a domain of their own have one.
pub fn is_demo_path(path: &str) -> bool {
    path.split('/')
        .find(|segment| !segment.is_empty())
        .is_some_and(|segment| segment.eq_ignore_ascii_case("demo"))
}

/// A place by the name the pill says, any case.
fn place_named(name: &str) -> Option<Place> {
    Place::named(name)
}

/// A setlist's tab by the name its pill says, any case.
fn tab_named(name: &str) -> Option<Tab> {
    Opened::Setlist(SetlistId(String::new()))
        .tabs()
        .iter()
        .copied()
        .find(|tab| crate::address::word(*tab).eq_ignore_ascii_case(name))
        .or_else(|| (name.eq_ignore_ascii_case(Tab::LightColours.name())).then_some(Tab::LightColours))
}

/// `text` with `%xx` and `+` decoded.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut n = 0;
    while n < bytes.len() {
        match bytes[n] {
            b'+' => out.push(b' '),
            b'%' if n + 2 < bytes.len() => match u8::from_str_radix(std::str::from_utf8(&bytes[n + 1..n + 3]).unwrap_or("zz"), 16) {
                Ok(byte) => {
                    out.push(byte);
                    n += 2;
                }
                Err(_) => out.push(b'%'),
            },
            byte => out.push(byte),
        }
        n += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `<org>/<token>`, each part decoded.
fn share_named(link: &str) -> Option<(String, String)> {
    let (org, token) = link.split_once('/')?;
    (!org.is_empty() && !token.is_empty() && !token.contains('/')).then(|| (decoded(org), decoded(token)))
}

/// What a page's `path` (the routes above, `/s/<org>/<token>`) and `query`
/// (without its `?`) ask for.
///
/// # Errors
///
/// A word that names nothing (the words).
pub fn parse(path: &str, query: &str) -> Result<Opening, String> {
    let mut opening = Opening {
        demo: is_demo_path(path),
        ..Opening::default()
    };
    if let Some((_, link)) = path.trim_end_matches('/').rsplit_once("/s/") {
        opening.share = share_named(link);
    }
    // The base (`/studio`) is the deploy's, not a route: read the segments from the
    // last place or `setlists` word on, so both `/home` and `/studio/home` mean Home.
    // A share link's path is its org and token, never a route.
    let segments: Vec<String> = if opening.share.is_some() {
        Vec::new()
    } else {
        path.split('/').filter(|segment| !segment.is_empty()).map(decoded).collect()
    };
    opening.callback = segments.ends_with(&["auth".to_owned(), "callback".to_owned()]);
    if let Some(at) = segments.iter().position(|segment| segment.eq_ignore_ascii_case("setlists")) {
        match &segments[at + 1..] {
            [id] => opening.setlist = Some(id.clone()),
            [id, tab, ..] => {
                opening.setlist = Some(id.clone());
                opening.tab = tab_named(tab);
            }
            [] => opening.place = Some(Place::Setlists),
        }
    } else if let Some(place) = segments
        .last()
        .and_then(|segment| place_named(segment))
        .filter(|place| *place != Place::Home)
    {
        // `/home` is no place of its own: it is what the app opens on with no words.
        opening.place = Some(place);
    }
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair
            .split_once('=')
            .map_or((pair, String::new()), |(key, value)| (key, decoded(value)));
        match key {
            "place" => {
                opening.place =
                    Some(place_named(&value).ok_or_else(|| format!("no place {value}: Home, Sessions, Setlists, Shows or Rig"))?)
            }
            "setlist" => opening.setlist = Some(value),
            "tab" => opening.tab = Some(tab_named(&value).ok_or_else(|| format!("no setlist tab {value}"))?),
            "song" => {
                opening.song = Some(
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|n| *n > 0)
                        .ok_or_else(|| format!("song={value}: a song's number, from 1"))?,
                )
            }
            "realtime" => opening.realtime = true,
            "share" => opening.share = Some(share_named(&value).ok_or_else(|| format!("share={value}: a link's <org>/<token>"))?),
            "org" => opening.org = Some(value),
            "fixture" => opening.fixture = true,
            "follow" => opening.follow = Some(value),
            "device" => opening.device = Some(value),
            "mode" => {
                opening.mode = crate::engine::mode_named(&value).ok_or_else(|| format!("mode={value}: Control, Synced, Follow or Full"))?
            }
            // Anything else is someone else's (a tracking word, a cache buster).
            _ => {}
        }
    }
    if opening.demo {
        // The demo is one sandbox: nothing in the address points it elsewhere.
        opening = Opening {
            share: None,
            org: None,
            fixture: false,
            follow: None,
            device: None,
            ..opening
        };
    }
    Ok(opening)
}

impl Opening {
    /// What this page's URL asks for (Home when it doesn't read).
    pub fn from_page() -> Opening {
        #[cfg(target_arch = "wasm32")]
        {
            let location = web_sys::window().map(|window| window.location());
            let path = location.as_ref().and_then(|location| location.pathname().ok()).unwrap_or_default();
            let query = location.as_ref().and_then(|location| location.search().ok()).unwrap_or_default();
            parse(&path, query.trim_start_matches('?')).unwrap_or_default()
        }
        #[cfg(not(target_arch = "wasm32"))]
        Opening {
            fixture: true,
            ..Opening::default()
        }
    }

    /// The place the URL asks for when `app` doesn't have it (`/signal` on
    /// Session): the page opens on Home and says where it lives.
    pub fn elsewhere(&self, app: launcher_model::navigation::App) -> Option<Place> {
        self.place.filter(|place| !app.has_place(*place))
    }

    /// Where the page opens in `app`: what the URL asks for, as `app` has it
    /// (a place or tab of another app's opens Home or the page's first tab).
    /// Whether the address asks for nothing but the app itself (its root,
    /// Home or the rig): what Signal's site opens straight into the rig on.
    /// A set, a tab, a share link, the demo or another machine named is
    /// the Launcher's to open.
    pub fn wants_rig_first(&self) -> bool {
        matches!(self.place, None | Some(Place::Home | Place::Rig))
            && self.setlist.is_none()
            && self.tab.is_none()
            && self.share.is_none()
            && !self.realtime
            && !self.demo
            && self.follow.is_none()
            && self.device.is_none()
            && !self.callback
    }

    pub fn in_app(&self, app: launcher_model::navigation::App, setlist: Option<SetlistId>) -> Where {
        self.at(setlist).within(app)
    }

    /// Where the page opens, `setlist` the id of the setlist asked for
    /// (by name, or by the share link).
    pub fn at(&self, setlist: Option<SetlistId>) -> Where {
        if self.realtime {
            let at = Where::at(Place::Home).push(Opened::Realtime);
            return self.tab.map_or_else(|| at.clone(), |tab| at.show_tab(tab));
        }
        let place = self.place.unwrap_or(if setlist.is_some() { Place::Setlists } else { Place::Home });
        let Some(id) = setlist else { return Where::at(place) };
        let mut at = Where::at(place).push(Opened::Setlist(id));
        if let Some(tab) = self.tab {
            at = at.show_tab(tab);
        }
        if let Some(song) = self.song {
            at = at.step_song(isize::try_from(song - 1).unwrap_or(0), usize::MAX);
        }
        at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_root_home_or_the_rig_open_straight_into_the_rig() {
        for (path, query) in [("/", ""), ("/home", ""), ("/rig", ""), ("/", "fixture")] {
            assert!(parse(path, query).unwrap().wants_rig_first(), "{path}?{query}");
        }
        for (path, query) in [
            ("/setlists", ""),
            ("/setlists/sunday", ""),
            ("/s/org/token", ""),
            ("/demo", ""),
            ("/", "tab=chart"),
            ("/", "follow=wss://x"),
            ("/sessions", ""),
            ("/auth/callback", "code=x&state=y"),
            ("/studio/auth/callback", "error=access_denied"),
        ] {
            assert!(!parse(path, query).unwrap().wants_rig_first(), "{path}?{query}");
        }
    }

    #[test]
    fn no_words_open_home() {
        assert_eq!(parse("/", "").unwrap().at(None), Where::at(Place::Home));
    }

    #[test]
    fn the_apps_routes_are_its_paths() {
        // The named home is the app's default view, under the deploy's base or not.
        for path in ["/home", "/Home/", "/studio/home"] {
            assert_eq!(parse(path, "").unwrap(), Opening::default(), "{path}");
        }
        // Every other place by its name.
        assert_eq!(parse("/sessions", "").unwrap().place, Some(Place::Sessions));
        assert_eq!(parse("/setlists", "").unwrap().place, Some(Place::Setlists));
        assert_eq!(parse("/rig", "").unwrap().place, Some(Place::Rig));
        assert_eq!(
            parse("/signal", "").unwrap().place,
            Some(Place::Rig),
            "the old name still opens the rig"
        );
        assert_eq!(parse("/shows", "").unwrap().place, Some(Place::LightShows));
        // A setlist by id or name, and its tab.
        let opening = parse("/setlists/Sunday%20Morning", "").unwrap();
        assert_eq!((opening.setlist.as_deref(), opening.tab), (Some("Sunday Morning"), None));
        let opening = parse("/setlists/sunday/lyrics", "").unwrap();
        assert_eq!((opening.setlist.as_deref(), opening.tab), (Some("sunday"), Some(Tab::Lyrics)));
        // The query still has the last word; other paths open Home.
        assert_eq!(parse("/home", "place=Sessions").unwrap().place, Some(Place::Sessions));
        assert_eq!(parse("/nowhere/at/all", "").unwrap().place, None);
        // A share link's org and token are never routes.
        let shared = parse("/s/home/setlists", "").unwrap();
        assert_eq!((shared.place, shared.setlist), (None, None));
    }

    #[test]
    fn a_setlists_tab_and_song_open_over_setlists() {
        let opening = parse("/", "setlist=Sunday%20Morning&tab=lyrics&song=2&utm=x").unwrap();
        assert_eq!(opening.setlist.as_deref(), Some("Sunday Morning"));
        let id = SetlistId("sunday".into());
        let at = opening.at(Some(id.clone()));
        assert_eq!(
            (at.place, at.top(), at.tab(), at.song),
            (Place::Setlists, Some(&Opened::Setlist(id)), Some(Tab::Lyrics), 1)
        );
    }

    #[test]
    fn a_share_link_is_its_path_or_its_word() {
        let link = |org: &str, token: &str| Some((org.to_owned(), token.to_owned()));
        assert_eq!(parse("/s/cbu/ab%2Bc", "").unwrap().share, link("cbu", "ab+c"));
        assert_eq!(parse("/studio/s/cbu/tok/", "").unwrap().share, link("cbu", "tok"));
        assert_eq!(
            parse("/", "share=cbu/tok&fixture").unwrap(),
            Opening {
                share: link("cbu", "tok"),
                fixture: true,
                ..Opening::default()
            }
        );
        assert_eq!(parse("/songs/x", "").unwrap().share, None);
        assert_eq!(parse("/s/tok", "").unwrap().share, None, "a link names its org");
        assert!(parse("/", "share=tok").is_err());
    }

    #[test]
    fn the_demo_is_its_path_and_takes_nothing_that_points_elsewhere() {
        for path in ["/demo", "/demo/", "/Demo/setlists"] {
            assert!(parse(path, "").unwrap().demo, "{path}");
        }
        assert!(
            !parse("/studio/demo", "").unwrap().demo
                && !parse("/home", "").unwrap().demo
                && !parse("/s/demo/tok", "").unwrap().demo
                && !parse("/", "demo=1").unwrap().demo
        );
        let opening = parse(
            "/demo",
            "share=cbu/tok&org=cbu&fixture&follow=wss://x&device=ws://y&setlist=Show&tab=lyrics",
        )
        .unwrap();
        assert_eq!(
            (opening.share, opening.org, opening.fixture, opening.follow, opening.device),
            (None, None, false, None, None)
        );
        assert_eq!(
            (opening.setlist.as_deref(), opening.tab),
            (Some("Show"), Some(Tab::Lyrics)),
            "where in the set is still the visitor's"
        );
    }

    #[test]
    fn a_word_naming_nothing_says_so() {
        assert!(parse("/", "tab=nowhere").unwrap_err().contains("nowhere"));
        assert!(parse("/", "song=0").is_err());
        assert!(parse("/", "place=Mars").is_err());
    }

    #[test]
    fn percent_words_decode() {
        assert_eq!(decoded("a+b%20c%2"), "a b c%2");
        assert_eq!(decoded("wss%3A%2F%2Fx"), "wss://x");
    }
}

#[cfg(test)]
mod apps {
    use super::*;
    use launcher_model::navigation::App;

    #[test]
    fn a_link_to_another_apps_page_opens_home_and_says_so() {
        let signal = parse("/signal", "").unwrap();
        assert_eq!(signal.elsewhere(App::Session), Some(Place::Rig));
        assert_eq!(signal.in_app(App::Session, None).place, Place::Home, "Session has no rig: Home");
        assert_eq!(signal.in_app(App::Ignition, None).place, Place::Home);
        assert_eq!(signal.elsewhere(App::Signal), None);
        assert_eq!(signal.in_app(App::Signal, None).place, Place::Rig);
        let sessions = parse("/sessions", "").unwrap();
        assert_eq!(sessions.in_app(App::Signal, None).place, Place::Home);
        assert_eq!(sessions.in_app(App::Session, None).place, Place::Sessions);
        let shows = parse("/shows", "").unwrap().in_app(App::Ignition, None);
        assert_eq!(
            (shows.top(), shows.tab()),
            (Some(&Opened::Realtime), Some(Tab::Ignition)),
            "Ignition shows no place: its live page"
        );
        assert_eq!(parse("/shows", "").unwrap().in_app(App::Session, None).place, Place::Home);
    }

    #[test]
    fn the_deep_links_every_app_keeps() {
        let id = SetlistId("sunday".into());
        for app in [App::Session, App::Signal, App::Ignition] {
            let setlist = parse("/setlists/sunday", "").unwrap().in_app(app, Some(id.clone()));
            assert_eq!(
                (setlist.place, setlist.top(), setlist.app),
                (Place::Setlists, Some(&Opened::Setlist(id.clone())), app)
            );
        }
        for app in [App::Session, App::Signal] {
            assert_eq!(
                parse("/home", "").unwrap().in_app(app, None),
                Where { app, ..Where::default() },
                "{app:?}"
            );
            assert_eq!(parse("/setlists", "").unwrap().in_app(app, None).place, Place::Setlists);
        }
        // Ignition is its live page alone: a set's opens on Ignition's tab, no set's on Realtime's.
        assert_eq!(
            parse("/setlists/sunday", "").unwrap().in_app(App::Ignition, Some(id)).tab(),
            Some(Tab::Ignition)
        );
        for nowhere in ["/home", "/setlists"] {
            let at = parse(nowhere, "").unwrap().in_app(App::Ignition, None);
            assert_eq!((at.top(), at.tab()), (Some(&Opened::Realtime), Some(Tab::Ignition)), "{nowhere}");
        }
    }

    #[test]
    fn a_tab_another_app_has_opens_the_first() {
        let id = SetlistId("sunday".into());
        let lyrics = parse("/setlists/sunday/lyrics", "").unwrap();
        assert_eq!(lyrics.in_app(App::Session, Some(id.clone())).tab(), Some(Tab::Lyrics));
        assert_eq!(
            lyrics.in_app(App::Ignition, Some(id.clone())).tab(),
            Some(Tab::Ignition),
            "Lyrics is Session's: Ignition's live page"
        );
        assert_eq!(lyrics.in_app(App::Signal, Some(id.clone())).tab(), Some(Tab::Overview));
        let signal = parse("/setlists/sunday/switches", "").unwrap();
        assert_eq!(
            signal.in_app(App::Session, Some(id.clone())).tab(),
            Some(Tab::Overview),
            "Switches is Signal's"
        );
        assert_eq!(signal.in_app(App::Signal, Some(id)).tab(), Some(Tab::Switches));
    }

    #[test]
    fn realtime_is_the_lights() {
        let realtime = parse("/", "realtime").unwrap();
        assert_eq!(realtime.in_app(App::Ignition, None).top(), Some(&Opened::Realtime));
        assert_eq!(realtime.in_app(App::Session, None).top(), None);
        assert_eq!(realtime.in_app(App::Signal, None).top(), None);
    }
}
