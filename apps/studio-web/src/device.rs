//! The page as a device an agent elsewhere can reach (docs/mcp/devices.md):
//! it dials the relay itself (a tab can't be dialled), signs in as the
//! page's own fts-auth user, says what it shows, and answers an agent's ops
//! from what it holds: where the set is playing, play, stop, seek, and the
//! open set's songs with their lights.
//!
//! **Only with its owner's consent**: `localStorage` `fts.device.access` is
//! `read` or `control` (none, or `off`: the page never links). The relay is
//! the deploy's (`config.json` `devices`) or `?device=<ws url>`. The token
//! is the page's sign-in for the deploy's relay, and for any other
//! `localStorage` `fts.device.token`: a link someone made can name a relay
//! of theirs, which is never sent the sign-in.
//!
//! [`answer`] is the page's half, plain: tested natively. The WebSocket
//! is the browser's ([`start`]).

use device_link::{Access, fault, gate};
use launcher_model::{RowKind, RunningOrder, SongLights};
use serde_json::{Value, json};
use show_position::{ShowAction, ShowPlayer, ShowPosition, SongOf};

/// What the page holds that an agent can ask of.
pub trait Page {
    fn player(&self) -> &dyn ShowPlayer;
    /// The set open, if one is.
    fn order(&self) -> Option<RunningOrder>;
    /// Each song's lights in the set open.
    fn lights(&self, order: &RunningOrder) -> Vec<(setlist::EntryId, SongLights)>;
    /// Now, in the player's clock (ms).
    fn now(&self) -> f64;
}

/// The ops the page serves: name, effect, what it does.
pub const OPS: &[(&str, &str, &str)] = &[
    (
        "read.get_transport",
        "reads",
        "Where the set is playing in this tab: the song (setlist, its number from 0, title), seconds into it, playing, rate.",
    ),
    ("read.get_followed_song", "reads", "The setlist and song this tab shows playing."),
    (
        "transport.play",
        "changes",
        "Play from where the set is; nothing open: the open set's first song from its start.",
    ),
    ("transport.stop", "changes", "Stop where it is."),
    (
        "transport.seek",
        "changes",
        "Go to `seconds` in the song open (playing on if it was); none open: the set's first song, there, stopped.",
    ),
    (
        "lighting.setlist",
        "reads",
        "The open set's songs, each with its light show (`sidecar` with its name and whether its file is here, `in_the_session`, or `dark`), as the tab read them.",
    ),
];

/// What the page shows, for the relay's list.
pub fn open_of(page: &dyn Page) -> Value {
    let at = page.player().position();
    let order = page.order();
    json!({
        "setlist": order.as_ref().map(|order| order.name.clone()),
        "song": title_of(order.as_ref(), &at),
        "playing": at.playing,
    })
}

fn title_of(order: Option<&RunningOrder>, at: &ShowPosition) -> Option<String> {
    let song = at.song.as_ref()?;
    order
        .filter(|order| order.id.0 == song.setlist)?
        .songs()
        .get(song.song)
        .map(|row| row.title.clone())
}

/// The reply to `request` (`ops`, `op`, `windows`; anything else isn't
/// served), with `access` checked against each op's effect.
pub fn answer(page: &dyn Page, access: Access, request: &Value) -> Result<Value, Value> {
    if request.get("ops").is_some() {
        return Ok(OPS
            .iter()
            .filter(|(_, effect, _)| access.allows(effect))
            .map(|(name, effect, description)| json!({ "name": name, "effect": effect, "description": description }))
            .collect());
    }
    if request.get("windows").is_some() {
        return Ok(json!([]));
    }
    let Some(op) = request.get("op") else {
        return Err(fault("not_served", "a web tab answers ops and op (ops lists them)"));
    };
    let name = op["name"].as_str().unwrap_or_default();
    let Some((name, effect, _)) = OPS.iter().find(|(served, ..)| *served == name) else {
        return Err(fault(
            "not_served",
            format!(
                "a web tab doesn't serve {name}: it serves {}",
                OPS.iter().map(|(name, ..)| *name).collect::<Vec<_>>().join(", ")
            ),
        ));
    };
    if let Some(refused) = gate(access, effect, name) {
        return Err(refused);
    }
    let args = &op["args"];
    let player = page.player();
    let acted = |action: ShowAction| {
        player
            .act(&action)
            .map(|()| Value::Null)
            .map_err(|why| json!({ "class": "refused", "message": why.to_string(), "detail": why }))
    };
    let first = || {
        page.order().filter(|order| !order.songs().is_empty()).map(|order| SongOf {
            setlist: order.id.0.clone(),
            song: 0,
        })
    };
    match *name {
        "read.get_transport" => {
            let at = player.position();
            let order = page.order();
            Ok(json!({
                "playing": at.playing,
                "seconds": at.at(page.now()),
                "rate": at.rate,
                "song": at.song.as_ref().map(|song| json!({ "setlist": song.setlist, "song": song.song, "title": title_of(order.as_ref(), &at) })),
            }))
        }
        "read.get_followed_song" => {
            let at = player.position();
            Ok(json!({ "setlist": at.song.as_ref().map(|song| song.setlist.clone()), "song": title_of(page.order().as_ref(), &at) }))
        }
        "transport.play" => match (player.position().song, first()) {
            (Some(_), _) => acted(ShowAction::Play),
            (None, Some(song)) => acted(ShowAction::PlayFrom { song, seconds: 0.0 }),
            (None, None) => Err(fault("not_found", "no set is open in this tab")),
        },
        "transport.stop" => match player.position().playing {
            true => acted(ShowAction::Pause),
            false => Ok(Value::Null),
        },
        "transport.seek" => {
            let seconds = args["seconds"]
                .as_f64()
                .ok_or_else(|| fault("bad_call", "transport.seek takes {seconds}"))?;
            match (player.position().song, first()) {
                (Some(_), _) => acted(ShowAction::Seek { seconds }),
                (None, Some(song)) => acted(ShowAction::Cue { song, seconds }),
                (None, None) => Err(fault("not_found", "no set is open in this tab")),
            }
        }
        "lighting.setlist" => {
            let order = page.order().ok_or_else(|| fault("not_found", "no set is open in this tab"))?;
            Ok(set_lights(&order, &page.lights(&order)))
        }
        _ => unreachable!("every op of OPS is answered"),
    }
}

/// The set's songs with their lights, as the desktop's `lighting.setlist`
/// says them (what a tab can't read, each song's clips, left out).
pub fn set_lights(order: &RunningOrder, lights: &[(setlist::EntryId, SongLights)]) -> Value {
    let songs: Vec<Value> = order
        .songs()
        .iter()
        .enumerate()
        .map(|(n, row)| {
            let show = match lights.iter().find(|(entry, _)| *entry == row.entry).map(|(_, lights)| lights) {
                Some(SongLights::Show { name }) => json!({ "kind": "sidecar", "name": name, "here": true }),
                Some(SongLights::Missing { name }) => json!({ "kind": "sidecar", "name": name, "here": false }),
                Some(SongLights::InTheSession) => json!({ "kind": "in_the_session" }),
                Some(SongLights::Dark) | None => json!({ "kind": "dark" }),
            };
            let length = match &row.what {
                RowKind::Song { length, .. } => *length,
                _ => None,
            };
            json!({ "n": n + 1, "entry": row.entry.0, "title": row.title, "show": show, "length": length })
        })
        .collect();
    let lit = songs.iter().filter(|song| song["show"]["kind"] != "dark").count();
    json!({ "setlist": order.id.0, "name": order.name, "songs": songs, "lit": lit })
}

/// The relay the page links to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Relay {
    pub url: String,
    /// The deploy's own, which may be told the page's sign-in.
    pub ours: bool,
}

impl Relay {
    /// Whether this page's own token (`fts.device.token`) is for it: a relay
    /// on this computer, or the one `kept` with it (`fts.device.relay`).
    pub fn takes_own_token(&self, kept: Option<&str>) -> bool {
        let host = self.url.split_once("://").map_or("", |(_, rest)| rest);
        let host = host.split(['/', '?', '#']).next().unwrap_or_default();
        // Only a port is left off: before an `@` stands a name, not where it is.
        let name = match host.rsplit_once(':') {
            Some((name, port)) if port.bytes().all(|digit| digit.is_ascii_digit()) => name,
            _ => host,
        };
        ["127.0.0.1", "localhost", "[::1]"].contains(&name) || kept == Some(&self.url)
    }

    /// The one the address names (`?device=`), else the deploy's.
    pub fn of(named: Option<String>, deploys: Option<String>) -> Option<Relay> {
        let url = named.or_else(|| deploys.clone())?;
        Some(Relay {
            ours: deploys.as_ref() == Some(&url),
            url,
        })
    }
}

/// The page's consent, as its owner set it (`localStorage`).
pub const ACCESS_KEY: &str = "fts.device.access";
/// A token for a relay of one's own, when the page isn't signed in.
pub const TOKEN_KEY: &str = "fts.device.token";
/// The relay that token is for, where it isn't on this computer.
pub const RELAY_KEY: &str = "fts.device.relay";
/// This tab's device id (`sessionStorage`).
pub const ID_KEY: &str = "fts.device.id";

#[cfg(target_arch = "wasm32")]
pub use browser::start;

#[cfg(target_arch = "wasm32")]
mod browser {
    //! The link in a browser: one WebSocket, dialled again with backoff
    //! (1 s doubling to 30 s) when it drops.

    use std::cell::RefCell;
    use std::rc::Rc;

    use device_link::{Access, Device, Platform, register_frame, reply};
    use serde_json::{Value, json};
    use wasm_bindgen::JsCast as _;
    use wasm_bindgen::closure::Closure;

    use super::{ACCESS_KEY, ID_KEY, Page, RELAY_KEY, Relay, TOKEN_KEY, answer, open_of};

    /// The link, kept for the page's life.
    pub struct Link {
        _state: Rc<RefCell<State>>,
    }

    struct State {
        url: String,
        token: String,
        device: Device,
        page: Rc<dyn Page>,
        socket: Option<web_sys::WebSocket>,
        shown: Value,
        wait_ms: i32,
        _closures: Vec<Closure<dyn FnMut(web_sys::MessageEvent)>>,
        _closed: Vec<Closure<dyn FnMut()>>,
    }

    fn local(key: &str) -> Option<String> {
        web_sys::window()?.local_storage().ok()??.get_item(key).ok()?
    }

    fn tab_id() -> String {
        let storage = web_sys::window().and_then(|window| window.session_storage().ok().flatten());
        if let Some(id) = storage.as_ref().and_then(|storage| storage.get_item(ID_KEY).ok().flatten()) {
            return id;
        }
        let id = format!(
            "web-{:08x}{:08x}",
            (js_sys::Math::random() * f64::from(u32::MAX)) as u32,
            (js_sys::Math::random() * f64::from(u32::MAX)) as u32
        );
        if let Some(storage) = storage {
            let _ = storage.set_item(ID_KEY, &id);
        }
        id
    }

    fn browser_name() -> String {
        let agent = web_sys::window()
            .and_then(|window| window.navigator().user_agent().ok())
            .unwrap_or_default();
        ["Edg/", "Firefox/", "Chrome/", "Safari/"]
            .iter()
            .find(|mark| agent.contains(*mark))
            .map_or("A browser", |mark| match *mark {
                "Edg/" => "Edge",
                "Firefox/" => "Firefox",
                "Chrome/" => "Chrome",
                _ => "Safari",
            })
            .to_owned()
    }

    /// The link, if the page's owner lets agents in and a relay is named;
    /// `token` is the page's sign-in, if the relay may have it.
    pub fn start(relay: Option<Relay>, token: Option<String>, app: &str, page: Rc<dyn Page>) -> Option<Link> {
        let access = local(ACCESS_KEY).and_then(|named| Access::named(&named)).unwrap_or(Access::Off);
        let relay = relay?;
        if access == Access::Off {
            web_sys::console::info_1(&"device link: off (Settings, or localStorage fts.device.access = read | control)".into());
            return None;
        }
        let own = relay.takes_own_token(local(RELAY_KEY).as_deref());
        let token = token.or_else(|| local(TOKEN_KEY).filter(|_| own))?;
        let url = relay.url;
        let device = Device {
            id: tab_id(),
            name: format!("{app} in {}", browser_name()),
            platform: Platform::Web,
            app: app.to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            access,
            open: Value::Null,
            online: false,
            seen: 0,
        };
        let state = Rc::new(RefCell::new(State {
            url,
            token,
            device,
            page,
            socket: None,
            shown: Value::Null,
            wait_ms: 1000,
            _closures: Vec::new(),
            _closed: Vec::new(),
        }));
        dial(&state);
        // What the page shows, sent when it changes.
        let watching = state.clone();
        let every = Closure::<dyn FnMut()>::new(move || send_open(&watching));
        if let Some(window) = web_sys::window() {
            let _ = window.set_interval_with_callback_and_timeout_and_arguments_0(every.as_ref().unchecked_ref(), 1000);
        }
        every.forget(); // For the page's life.
        Some(Link { _state: state })
    }

    fn send(state: &State, frame: &Value) {
        if let Some(socket) = &state.socket
            && socket.ready_state() == web_sys::WebSocket::OPEN
        {
            let _ = socket.send_with_str(&frame.to_string());
        }
    }

    fn send_open(state: &Rc<RefCell<State>>) {
        let mut state = state.borrow_mut();
        let now = open_of(&*state.page);
        if now != state.shown
            && state
                .socket
                .as_ref()
                .is_some_and(|socket| socket.ready_state() == web_sys::WebSocket::OPEN)
        {
            send(&state, &json!({ "open": now }));
            state.shown = now;
        }
    }

    fn dial(state: &Rc<RefCell<State>>) {
        let url = state.borrow().url.clone();
        let Ok(socket) = web_sys::WebSocket::new(&url) else {
            again(state);
            return;
        };
        let opened = {
            let state = state.clone();
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |_| {
                let mut state = state.borrow_mut();
                let mut device = state.device.clone();
                device.open = open_of(&*state.page);
                state.shown = device.open.clone();
                send(&state, &register_frame(&state.token, &device));
            })
        };
        let heard = {
            let state = state.clone();
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
                let Some(text) = event.data().as_string() else { return };
                let Ok(request) = serde_json::from_str::<Value>(&text) else {
                    return;
                };
                if request.get("registered").is_some() {
                    state.borrow_mut().wait_ms = 1000;
                    web_sys::console::info_1(&format!("device link: registered as {}", request["registered"]["id"]).into());
                    return;
                }
                if let Some(refused) = request.get("refused") {
                    web_sys::console::warn_1(&format!("device link: refused: {refused}").into());
                    return;
                }
                let (page, access) = {
                    let state = state.borrow();
                    (state.page.clone(), state.device.access)
                };
                let answered = reply(&request["id"], answer(&*page, access, &request));
                send(&state.borrow(), &answered);
            })
        };
        let closed = {
            let state = state.clone();
            Closure::<dyn FnMut()>::new(move || again(&state))
        };
        socket.set_onopen(Some(opened.as_ref().unchecked_ref()));
        socket.set_onmessage(Some(heard.as_ref().unchecked_ref()));
        socket.set_onclose(Some(closed.as_ref().unchecked_ref()));
        let mut held = state.borrow_mut();
        held.socket = Some(socket);
        held._closures = vec![opened, heard];
        held._closed = vec![closed];
    }

    fn again(state: &Rc<RefCell<State>>) {
        let wait = {
            let mut held = state.borrow_mut();
            held.socket = None;
            let wait = held.wait_ms;
            held.wait_ms = (wait * 2).min(30_000);
            wait
        };
        let state = state.clone();
        let later = Closure::once_into_js(move || dial(&state));
        if let Some(window) = web_sys::window() {
            let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(later.unchecked_ref(), wait);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::ClockPlayer;
    use launcher_model::Row;
    use setlist::{EntryId, SetlistId};

    struct Tab {
        player: ClockPlayer,
        order: RunningOrder,
    }

    impl Page for Tab {
        fn player(&self) -> &dyn ShowPlayer {
            &self.player
        }
        fn order(&self) -> Option<RunningOrder> {
            Some(self.order.clone())
        }
        fn lights(&self, order: &RunningOrder) -> Vec<(EntryId, SongLights)> {
            vec![
                (order.rows[0].entry, SongLights::Show { name: "Recital".into() }),
                (order.rows[1].entry, SongLights::Dark),
            ]
        }
        fn now(&self) -> f64 {
            crate::show::now_ms()
        }
    }

    fn tab() -> Tab {
        let row = |n: usize, title: &str| Row {
            entry: EntryId(n as u64),
            what: RowKind::Song {
                number: n,
                artist: None,
                key: None,
                tempo: None,
                length: Some(200.0),
                folder: None,
            },
            title: title.into(),
            notes: String::new(),
            segue: false,
            art: None,
        };
        let order = RunningOrder {
            id: SetlistId("recital".into()),
            name: "Recital".into(),
            detail: String::new(),
            venue: String::new(),
            notes: String::new(),
            rows: vec![row(1, "Fire"), row(2, "For You")],
            cued: false,
            facts: launcher_model::SetFacts::default(),
            teams: Vec::new(),
            lights: Vec::new(),
            rigs: Vec::new(),
        };
        Tab {
            player: ClockPlayer::default(),
            order,
        }
    }

    fn op(name: &str, args: Value) -> Value {
        json!({ "op": { "name": name, "args": args } })
    }

    #[test]
    fn a_relay_a_link_names_is_never_sent_the_sign_in() {
        let (ours, theirs) = (Some("wss://devices.example".to_owned()), Some("wss://elsewhere.example".to_owned()));
        assert!(Relay::of(None, ours.clone()).unwrap().ours);
        assert!(Relay::of(ours.clone(), ours.clone()).unwrap().ours);
        assert!(!Relay::of(theirs.clone(), ours).unwrap().ours);
        assert!(!Relay::of(theirs, None).unwrap().ours);
        assert_eq!(Relay::of(None, None), None);
        let own = |url: &str, kept: Option<&str>| Relay::of(Some(url.to_owned()), None).unwrap().takes_own_token(kept);
        assert!(own("ws://127.0.0.1:8123/x", None) && own("ws://localhost", None));
        assert!(!own("wss://localhost.example/127.0.0.1", None) && !own("wss://127.0.0.1@example.com", None));
        assert!(!own("wss://localhost:x@example.com/", None) && !own("wss://localhost:1@example.com", None));
        assert!(own("ws://[::1]:8123/x", None) && own("ws://[::1]/x", None));
        assert!(own("wss://mine.example", Some("wss://mine.example")));
    }

    #[test]
    fn an_agent_plays_stops_and_reads_where_the_tab_is() {
        let tab = tab();
        answer(&tab, Access::Control, &op("transport.play", json!({}))).unwrap();
        let at = answer(&tab, Access::Control, &op("read.get_transport", json!({}))).unwrap();
        assert_eq!((at["playing"].clone(), at["song"]["title"].clone()), (json!(true), json!("Fire")));
        answer(&tab, Access::Control, &op("transport.seek", json!({ "seconds": 30.0 }))).unwrap();
        answer(&tab, Access::Control, &op("transport.stop", json!({}))).unwrap();
        let at = answer(&tab, Access::Control, &op("read.get_transport", json!({}))).unwrap();
        assert_eq!(at["playing"], false);
        assert!(at["seconds"].as_f64().unwrap() >= 30.0);
        assert_eq!(open_of(&tab), json!({ "setlist": "Recital", "song": "Fire", "playing": false }));
    }

    #[test]
    fn the_sets_songs_come_with_their_lights() {
        let lit = answer(&tab(), Access::Read, &op("lighting.setlist", json!({}))).unwrap();
        assert_eq!(
            lit["songs"][0]["show"],
            json!({ "kind": "sidecar", "name": "Recital", "here": true })
        );
        assert_eq!(lit["songs"][1]["show"]["kind"], "dark");
        assert_eq!(lit["lit"], 1);
    }

    #[test]
    fn a_read_only_tab_answers_reads_and_refuses_the_rest() {
        let tab = tab();
        let refused = answer(&tab, Access::Read, &op("transport.play", json!({}))).unwrap_err();
        assert_eq!(refused["class"], "not_allowed");
        assert!(!tab.player.position().playing);
        let listed = answer(&tab, Access::Read, &json!({ "ops": {} })).unwrap();
        assert!(listed.as_array().unwrap().iter().all(|op| op["effect"] == "reads"));
        assert_eq!(
            answer(&tab, Access::Control, &op("mixer.set_volume", json!({}))).unwrap_err()["class"],
            "not_served"
        );
    }
}
