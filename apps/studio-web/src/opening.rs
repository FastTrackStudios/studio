//! Where the page opens: Home, or what its URL asks for. studio-ios's
//! launch arguments as query words (`?setlist=Sunday Morning&tab=chart&song=2`),
//! plus how the library is reached: a share link (`/s/<org>/<token>`, or
//! `?share=<org>/<token>`), an organization (`?org=`), the made-up library
//! (`?fixture`), and another device to follow (`?follow=wss://…`).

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
            // A page opens hearing nothing: listening is a choice.
            mode: launcher_model::device_mode::Mode::Control,
        }
    }
}

/// A place by the name the pill says, any case.
fn place_named(name: &str) -> Option<Place> {
    launcher_model::navigation::PLACES.into_iter().find(|place| place.name().eq_ignore_ascii_case(name))
}

/// A setlist's tab by the name its pill says, any case.
fn tab_named(name: &str) -> Option<Tab> {
    Opened::Setlist(SetlistId(String::new())).tabs().iter().copied().find(|tab| tab.name().eq_ignore_ascii_case(name))
}

/// `text` with `%xx` and `+` decoded.
fn decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut n = 0;
    while n < bytes.len() {
        match bytes[n] {
            b'+' => out.push(b' '),
            b'%' if n + 2 < bytes.len() => {
                match u8::from_str_radix(std::str::from_utf8(&bytes[n + 1..n + 3]).unwrap_or("zz"), 16) {
                    Ok(byte) => {
                        out.push(byte);
                        n += 2;
                    }
                    Err(_) => out.push(b'%'),
                }
            }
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

/// What a page's `path` (`/s/<org>/<token>`) and `query` (without its `?`) ask for.
///
/// # Errors
///
/// A word that names nothing (the words).
pub fn parse(path: &str, query: &str) -> Result<Opening, String> {
    let mut opening = Opening::default();
    if let Some((_, link)) = path.trim_end_matches('/').rsplit_once("/s/") {
        opening.share = share_named(link);
    }
    for pair in query.split('&').filter(|pair| !pair.is_empty()) {
        let (key, value) = pair.split_once('=').map_or((pair, String::new()), |(key, value)| (key, decoded(value)));
        match key {
            "place" => opening.place = Some(place_named(&value).ok_or_else(|| format!("no place {value}: Home, Sessions, Setlists or Signal"))?),
            "setlist" => opening.setlist = Some(value),
            "tab" => opening.tab = Some(tab_named(&value).ok_or_else(|| format!("no setlist tab {value}"))?),
            "song" => opening.song = Some(value.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| format!("song={value}: a song's number, from 1"))?),
            "realtime" => opening.realtime = true,
            "share" => opening.share = Some(share_named(&value).ok_or_else(|| format!("share={value}: a link's <org>/<token>"))?),
            "org" => opening.org = Some(value),
            "fixture" => opening.fixture = true,
            "follow" => opening.follow = Some(value),
            "device" => opening.device = Some(value),
            "mode" => opening.mode = crate::engine::mode_named(&value).ok_or_else(|| format!("mode={value}: Control, Synced, Follow or Full"))?,
            // Anything else is someone else's (a tracking word, a cache buster).
            _ => {}
        }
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
        Opening { fixture: true, ..Opening::default() }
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
    fn no_words_open_home() {
        assert_eq!(parse("/", "").unwrap().at(None), Where::at(Place::Home));
    }

    #[test]
    fn a_setlists_tab_and_song_open_over_setlists() {
        let opening = parse("/", "setlist=Sunday%20Morning&tab=lyrics&song=2&utm=x").unwrap();
        assert_eq!(opening.setlist.as_deref(), Some("Sunday Morning"));
        let id = SetlistId("sunday".into());
        let at = opening.at(Some(id.clone()));
        assert_eq!((at.place, at.top(), at.tab(), at.song), (Place::Setlists, Some(&Opened::Setlist(id)), Some(Tab::Lyrics), 1));
    }

    #[test]
    fn a_share_link_is_its_path_or_its_word() {
        let link = |org: &str, token: &str| Some((org.to_owned(), token.to_owned()));
        assert_eq!(parse("/s/cbu/ab%2Bc", "").unwrap().share, link("cbu", "ab+c"));
        assert_eq!(parse("/studio/s/cbu/tok/", "").unwrap().share, link("cbu", "tok"));
        assert_eq!(parse("/", "share=cbu/tok&fixture").unwrap(), Opening { share: link("cbu", "tok"), fixture: true, ..Opening::default() });
        assert_eq!(parse("/songs/x", "").unwrap().share, None);
        assert_eq!(parse("/s/tok", "").unwrap().share, None, "a link names its org");
        assert!(parse("/", "share=tok").is_err());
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
