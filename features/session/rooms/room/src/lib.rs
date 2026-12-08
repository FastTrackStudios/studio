//! A room: an organization's lasting place to play together, reached by
//! one link that never changes (`https://fasttrackstudio.app/join/<room>`).
//! Its **leader** loads a setlist or a lone session and drives the
//! transport; everyone else follows, and keeps following when the leader
//! loads something else, without reconnecting. Nobody leading, the link
//! opens the room's setlist to practise alone ([`Room::opens`]).
//!
//! - [`Room`] and [`Rooms`]: the rooms as an organization keeps them (old
//!   Studio: one file per room in the org's Rooms folder), with
//!   [`RoomAction`] and [`Rooms::apply`]: making one, leading it, loading
//!   into it, a guest coming, the leader leaving.
//! - [`RoomDoc`]: what a live room shares while it is live: what is loaded
//!   (each load counted) and where the leader shares it to be edited
//!   together ([`Share`]).
//! - [`link_of`] and [`parse_link`]: a room's one link, and the room any
//!   form of it names.
//!
//! Who is in a room, their roles (leader, member, guest) and what each may
//! do are `session`'s; connecting to the leader is `carrier`'s
//! `connection.connect` with the room's link. **Not here**: the pass a
//! leader admits members by. It is a credential, made new each time a room
//! is led and written only to the room's file, which only the
//! organization's people can read: the store keeps it, and no value here
//! (logged, sent, listed) holds it.
//!
//! Old Studio: `studio-core/session/room` (`record.rs`, `state.rs`) and
//! `engine-collab/src/room.rs` (`ROOM`, `ROOMS`, `ROOM_CREATE`,
//! `ROOM_LEAD`, `ROOM_LOAD`) at `6985ad98f`.
#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

use alloc::{format, string::String, vec::Vec};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where a room's link points.
pub const JOIN_BASE: &str = "https://fasttrackstudio.app/join/";

/// The same link in the app's own scheme: what opens Studio on a phone or
/// tablet straight into the room.
pub const APP_JOIN_BASE: &str = "fasttrackstudio://join/";

/// A room's id: lower-case letters, digits and dashes, made once.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
pub struct RoomId(String);

impl RoomId {
    /// `id` as a room's id, when it is one.
    pub fn parse(id: &str) -> Result<RoomId, RoomError> {
        let ok = !id.is_empty() && id.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
        if ok {
            Ok(RoomId(id.into()))
        } else {
            Err(RoomError::NotALink { link: id.into() })
        }
    }

    /// A new room's id from its name and something that makes it unique
    /// (old Studio: the name's slug and a random suffix), e.g. `sunday-band-x7k2`.
    pub fn from_name(name: &str, suffix: &str) -> Result<RoomId, RoomError> {
        let mut id = String::new();
        for c in name.chars().chain(['-']).chain(suffix.chars()) {
            let c = c.to_ascii_lowercase();
            if c.is_ascii_lowercase() || c.is_ascii_digit() {
                id.push(c);
            } else if !id.is_empty() && !id.ends_with('-') {
                id.push('-');
            }
        }
        RoomId::parse(id.trim_end_matches('-'))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RoomId {
    type Error = RoomError;
    fn try_from(id: String) -> Result<RoomId, RoomError> {
        RoomId::parse(&id)
    }
}

impl From<RoomId> for String {
    fn from(id: RoomId) -> String {
        id.0
    }
}

/// The link of room `id`.
pub fn link_of(id: &RoomId) -> String {
    format!("{JOIN_BASE}{}", id.0)
}

/// The room a link names: the whole link, the link without its scheme, the
/// link in the app's scheme, or the bare id.
pub fn parse_link(link: &str) -> Result<RoomId, RoomError> {
    let link = link.trim();
    let rest = link
        .strip_prefix("https://")
        .or_else(|| link.strip_prefix("http://"))
        .unwrap_or(link);
    let id = match rest
        .strip_prefix("fasttrackstudio.app/join/")
        .or_else(|| link.strip_prefix(APP_JOIN_BASE))
    {
        Some(id) => id.trim_end_matches('/'),
        None if rest.contains('/') => return Err(RoomError::NotALink { link: link.into() }),
        None => rest,
    };
    RoomId::parse(id).map_err(|_| RoomError::NotALink { link: link.into() })
}

/// What is loaded into a room.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoadedKind {
    Setlist,
    Session,
}

/// What the leader loaded: a setlist, or a lone session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Loaded {
    pub kind: LoadedKind,
    /// The file, relative to the Studio folder when it is inside it (the
    /// same file on every device), else as it is.
    pub path: String,
    /// What the room shows it as.
    #[serde(default)]
    pub title: String,
}

impl Loaded {
    /// `path` loaded: a `.setlist` is a setlist; anything else opens as a
    /// session (old `Loaded::of_path`).
    pub fn of_path(path: &str, title: &str) -> Loaded {
        let kind = if path.to_ascii_lowercase().ends_with(".setlist") {
            LoadedKind::Setlist
        } else {
            LoadedKind::Session
        };
        Loaded {
            kind,
            path: path.into(),
            title: title.into(),
        }
    }
}

/// Where a live room's leader is reached. The pass is not here (see the
/// crate's docs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Live {
    /// The leader's name, as the room shows it.
    pub leader: String,
    /// The leader's endpoint: who leads it.
    pub endpoint: String,
    /// Its addresses (`ip:port`), dialled directly on a local network.
    #[serde(default)]
    pub addrs: Vec<String>,
    /// Its relays (`https://…`): what a browser dials it through.
    #[serde(default)]
    pub relays: Vec<String>,
}

/// Someone who came as a guest (no account in the organization: follows,
/// edits nothing), known by the endpoint their device proved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Guest {
    pub id: String,
    pub name: String,
    pub visits: u64,
    /// When they first came, and last, in milliseconds since the epoch.
    pub first_ms: u64,
    pub last_ms: u64,
}

/// What a room calls the guest whose device is endpoint `id`: the same on
/// every device and every visit.
pub fn guest_name(id: &str) -> String {
    format!("Guest {}", id.chars().take(6).collect::<String>())
}

/// One room.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Room {
    pub id: RoomId,
    pub name: String,
    /// The organization that owns it (its slug).
    pub org: String,
    /// Where its leader is, while it's live.
    #[serde(default)]
    pub live: Option<Live>,
    /// What its leader last loaded: what the link opens to practise while
    /// nobody leads it.
    #[serde(default)]
    pub setlist: Option<Loaded>,
    /// The guests who have come, in the order they first came.
    #[serde(default)]
    pub guests: Vec<Guest>,
}

/// What opening a room's link does now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Opens<'a> {
    /// Someone leads it: follow them.
    Leader(&'a Live),
    /// Nobody leads it: open its setlist on your own, to practise.
    Practice(&'a Loaded),
    /// Nobody leads it, and nothing has been loaded into it yet.
    Nothing,
}

impl Room {
    /// The room's one link.
    pub fn link(&self) -> String {
        link_of(&self.id)
    }

    pub fn opens(&self) -> Opens<'_> {
        match (&self.live, &self.setlist) {
            (Some(live), _) => Opens::Leader(live),
            (None, Some(setlist)) => Opens::Practice(setlist),
            (None, None) => Opens::Nothing,
        }
    }

    fn led_by(&self, endpoint: &str) -> Result<(), RoomError> {
        match &self.live {
            Some(live) if live.endpoint == endpoint => Ok(()),
            Some(_) => Err(RoomError::NotTheLeader { room: self.id.clone() }),
            None => Err(RoomError::NotLive { room: self.id.clone() }),
        }
    }
}

/// Every room there is here, by id.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct Rooms {
    rooms: Vec<Room>,
}

impl Rooms {
    /// The rooms a store holds: a repeated id keeps its first; by id.
    pub fn from_rooms(rooms: impl IntoIterator<Item = Room>) -> Rooms {
        let mut all = Rooms::default();
        for room in rooms {
            if all.room(&room.id).is_none() {
                all.rooms.push(room);
            }
        }
        all.rooms.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }

    /// Every room (old `ROOMS`).
    pub fn rooms(&self) -> &[Room] {
        &self.rooms
    }

    /// An organization's rooms (old `ROOMS` with `org`).
    pub fn of_org<'a>(&'a self, org: &'a str) -> impl Iterator<Item = &'a Room> {
        self.rooms.iter().filter(move |room| room.org == org)
    }

    pub fn room(&self, id: &RoomId) -> Option<&Room> {
        self.rooms.iter().find(|room| room.id == *id)
    }

    fn room_mut(&mut self, id: &RoomId) -> Result<&mut Room, RoomError> {
        self.rooms
            .iter_mut()
            .find(|room| room.id == *id)
            .ok_or_else(|| RoomError::NoSuchRoom { room: id.clone() })
    }

    /// The rooms after `action`, or why it's refused.
    pub fn apply(&self, action: &RoomAction) -> Result<Rooms, RoomError> {
        let mut next = self.clone();
        match action {
            RoomAction::CreateRoom { id, name, org } => {
                let (name, org) = (name.trim(), org.trim());
                if name.is_empty() {
                    return Err(RoomError::Missing { what: Needs::Name });
                }
                if org.is_empty() {
                    return Err(RoomError::Missing { what: Needs::Organization });
                }
                if self.room(id).is_some() {
                    return Err(RoomError::RoomExists { room: id.clone() });
                }
                next.rooms.push(Room {
                    id: id.clone(),
                    name: name.into(),
                    org: org.into(),
                    live: None,
                    setlist: None,
                    guests: Vec::new(),
                });
                next.rooms.sort_by(|a, b| a.id.cmp(&b.id));
            }
            RoomAction::LeadRoom { room, live, take } => {
                let room = next.room_mut(room)?;
                if let Some(now) = &room.live
                    && now.endpoint != live.endpoint
                    && !take
                {
                    return Err(RoomError::LedByAnother {
                        room: room.id.clone(),
                        leader: now.leader.clone(),
                    });
                }
                room.live = Some(live.clone());
            }
            RoomAction::StopLeadingRoom { room, endpoint } => {
                let room = next.room_mut(room)?;
                room.led_by(endpoint)?;
                room.live = None;
            }
            RoomAction::LoadIntoRoom { room, endpoint, loaded } => {
                let room = next.room_mut(room)?;
                room.led_by(endpoint)?;
                if loaded.path.trim().is_empty() {
                    return Err(RoomError::Missing { what: Needs::Path });
                }
                room.setlist = Some(loaded.clone());
            }
            RoomAction::GuestCame { room, guest, at_ms } => {
                let room = next.room_mut(room)?;
                match room.guests.iter_mut().find(|known| known.id == *guest) {
                    Some(known) => {
                        known.visits += 1;
                        known.last_ms = known.last_ms.max(*at_ms);
                    }
                    None => room.guests.push(Guest {
                        id: guest.clone(),
                        name: guest_name(guest),
                        visits: 1,
                        first_ms: *at_ms,
                        last_ms: *at_ms,
                    }),
                }
            }
        }
        Ok(next)
    }
}

/// Everything anyone can do to the rooms. As JSON
/// `{"action": "create_room", "id": "sunday-band-x7k2", "name": "Sunday band", "org": "grace"}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum RoomAction {
    /// Make a room for an organization (old `ROOM_CREATE`). Its id is
    /// chosen by whoever makes it ([`RoomId::from_name`]); its link never
    /// changes. Refused without a name or an organization.
    CreateRoom { id: RoomId, name: String, org: String },
    /// Lead a room from the device at `live.endpoint` (old `ROOM_LEAD`). A
    /// room another device leads is refused unless `take` (after that
    /// device went away without leaving).
    LeadRoom {
        room: RoomId,
        live: Live,
        #[serde(default)]
        take: bool,
    },
    /// The leader leaves: nobody leads it, and its link opens its setlist
    /// to practise.
    StopLeadingRoom { room: RoomId, endpoint: String },
    /// Load a setlist or a lone session into a room its leader leads (old
    /// `ROOM_LOAD`): everyone in it opens it too, and it becomes the room's
    /// setlist. Opening it is the engine's.
    LoadIntoRoom { room: RoomId, endpoint: String, loaded: Loaded },
    /// A guest's device came, by the endpoint it proved: one more visit,
    /// or a new guest.
    GuestCame { room: RoomId, guest: String, at_ms: u64 },
}

/// What a room needs that it wasn't given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Needs {
    Name,
    Organization,
    Path,
}

/// Why a room action was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "error", rename_all = "snake_case")]
pub enum RoomError {
    #[error("{link:?} isn't a room's link")]
    NotALink { link: String },
    #[error("there's no room {}", room.0)]
    NoSuchRoom { room: RoomId },
    #[error("room {} already exists", room.0)]
    RoomExists { room: RoomId },
    #[error("a room needs {what:?}")]
    Missing { what: Needs },
    #[error("{leader} leads {} now: lead it with take to lead it instead", room.0)]
    LedByAnother { room: RoomId, leader: String },
    #[error("nobody leads room {}", room.0)]
    NotLive { room: RoomId },
    #[error("this device doesn't lead room {}", room.0)]
    NotTheLeader { room: RoomId },
    #[error("load {load} was replaced while it was shared")]
    ShareOfAnOldLoad { load: u64 },
    /// The store couldn't keep the change (a folder not writable).
    #[error("the rooms couldn't be kept: {why}")]
    NotKept { why: String },
}

/// Where the rooms are kept: every room there is here, and the rooms'
/// actions by their rule ([`Rooms::apply`]), each kept before it's answered.
/// What a room's file holds and where is the store's; Studio's keeps one
/// plain file a room in a folder the configuration names.
#[architect::service]
pub trait RoomStore {
    /// Every room, read now.
    fn rooms(&self) -> Rooms;

    /// Do `action` to the rooms and keep it, or say why not; a refused
    /// action changes nothing.
    fn execute(&self, action: RoomAction) -> Result<(), RoomError>;

    /// What couldn't be read (a room file that isn't one), each with its file.
    fn problems(&self) -> Vec<String>;
}

/// The JSON Schema of [`RoomAction`].
pub fn action_schema() -> schemars::Schema {
    schemars::schema_for!(RoomAction)
}

/// What a live room shares, apart from its file: what is loaded (each load
/// counted, so a member knows a new one from the same one again) and where
/// the leader shares it to be edited together. Written by the leader;
/// gone when the room stops being live.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RoomDoc {
    /// How many loads there have been; the current one's number.
    pub load: u64,
    pub loaded: Option<Loaded>,
    pub share: Option<Share>,
}

/// Where the leader shares a load, for everyone in the room to edit it
/// together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Share {
    /// The load it shares: a member joins it only once it has opened that load.
    pub load: u64,
    /// How to reach it: a `carrier::Invite`'s text. It may hold a pass.
    pub invite: String,
    #[serde(default)]
    pub addrs: Vec<String>,
}

impl RoomDoc {
    /// The doc with `loaded` as a new load. A share of an earlier load stays
    /// until the leader shares this one.
    pub fn load(&self, loaded: Loaded) -> RoomDoc {
        RoomDoc {
            load: self.load + 1,
            loaded: Some(loaded),
            share: self.share.clone(),
        }
    }

    /// The doc with `share` as where the current load is shared. Refused
    /// for a load that isn't the current one.
    pub fn share(&self, share: Share) -> Result<RoomDoc, RoomError> {
        if share.load != self.load || self.loaded.is_none() {
            return Err(RoomError::ShareOfAnOldLoad { load: share.load });
        }
        Ok(RoomDoc {
            share: Some(share),
            ..self.clone()
        })
    }

    /// Whether a member who has opened load `opened` should join the share.
    pub fn joinable(&self, opened: u64) -> Option<&Share> {
        self.share.as_ref().filter(|share| share.load == opened)
    }
}

#[cfg(test)]
mod tests;
