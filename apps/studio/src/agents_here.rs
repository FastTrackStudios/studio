//! The agents at work in this window, in the session as people are: each by
//! its name, with a colour of its own and a cursor where it last worked, for
//! this window and everyone else's. An agent works for this window's person
//! (`PersonKind::Agent`), in their role and on their copy of the song; what
//! it did is in the steps (`crate::steps`), said to be its.
//!
//! It's here while it works and a minute after its last call.

use actions::Action;
use project::ProjectState;
use serde_json::Value;
use session::{Author, DeviceId, DeviceKind, PersonId, PersonKind, Pointer, Presence, Session, SessionAction};

/// How long an agent that does nothing more is still shown, ms.
const STAYS_MS: f64 = 60_000.0;
/// How often it's said to be here, ms: well inside the session's own
/// timeout ([`session::PRESENCE_TIMEOUT_MS`]).
const SAID_MS: f64 = 2_000.0;

/// One agent at work here.
#[derive(Debug, Clone, PartialEq)]
struct Here {
    name: String,
    author: Author,
    presence: Presence,
    acted_ms: f64,
    /// When the session was last told; none: not since it moved.
    said_ms: Option<f64>,
}

/// The agents at work in this window.
#[derive(Debug, Default)]
pub(crate) struct AgentsHere(Vec<Here>);

/// What an action works on, in the song.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Touched {
    items: Vec<item::ItemId>,
    tracks: Vec<track::TrackId>,
    seconds: Option<f64>,
}

/// What `action` works on in `project`: the items and the tracks it names,
/// and the time, its own or the first item's.
pub(crate) fn touched(action: &Action, project: &ProjectState) -> Touched {
    let said = serde_json::to_value(action).unwrap_or_default();
    let contract = action.name().contract;
    let ids = |names: &[&str]| -> Vec<u64> {
        names
            .iter()
            .filter_map(|name| said.get(name))
            .flat_map(|value| value.as_array().cloned().unwrap_or_else(|| vec![value.clone()]))
            .filter_map(|value| value.as_u64().or_else(|| value.get("track").and_then(Value::as_u64)))
            .collect()
    };
    let of_items = matches!(
        contract,
        "item" | "audio_item" | "midi_item" | "takes" | "lighting_item" | "video_item"
    );
    let items: Vec<&item::Item> = ids(if of_items {
        &["item", "items", "id", "ids"]
    } else {
        &["item", "items"]
    })
    .into_iter()
    .filter_map(|id| project.items.get(item::ItemId(id)))
    .collect();
    let of_tracks = matches!(contract, "track" | "mixer");
    let named = ids(if of_tracks {
        &["track", "tracks", "id", "ids"]
    } else {
        &["track", "tracks"]
    });
    let mut tracks: Vec<track::TrackId> = named
        .into_iter()
        .map(track::TrackId)
        .filter(|id| project.tracks.get(*id).is_some())
        .collect();
    for item in &items {
        if !tracks.contains(&item.track) {
            tracks.push(item.track);
        }
    }
    let at = ["at", "position", "start", "from"]
        .iter()
        .find_map(|name| said.get(name).and_then(Value::as_f64));
    let first = items.iter().map(|item| item.position).min_by(f64::total_cmp);
    Touched {
        items: items.iter().map(|item| item.id).collect(),
        tracks,
        seconds: at.or(first).filter(|at| at.is_finite()),
    }
}

/// The agent called `name` working for `me`: the same each time it comes
/// back, another for another person's or another window's.
pub(crate) fn author_of(name: &str, me: Author) -> Author {
    let bytes = me
        .person
        .0
        .to_le_bytes()
        .into_iter()
        .chain(me.device.0.to_le_bytes())
        .chain(name.bytes());
    let id = bytes.fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    // The top bit is a guest's (`session-host`'s `GUEST`), and 0 the engine's.
    let id = (id >> 1).max(1);
    Author {
        person: PersonId(id),
        device: DeviceId(id),
    }
}

impl AgentsHere {
    /// The agent `name`, working for `me`, did something at `now_ms` to
    /// what's `touched` (`elsewhere`: the time it's drawn at until it has
    /// one of its own).
    pub(crate) fn did(&mut self, name: &str, me: Author, touched: Touched, elsewhere: f64, now_ms: f64) {
        let author = author_of(name, me);
        let known = self.0.iter().position(|here| here.author == author);
        let index = known.unwrap_or_else(|| {
            self.0.push(Here {
                name: name.to_owned(),
                author,
                presence: Presence::default(),
                acted_ms: now_ms,
                said_ms: None,
            });
            self.0.len() - 1
        });
        let here = &mut self.0[index];
        here.acted_ms = now_ms;
        let was = here.presence.clone();
        if !touched.tracks.is_empty() || touched.seconds.is_some() {
            let before = here.presence.pointer;
            here.presence.pointer = Some(Pointer {
                seconds: touched.seconds.or(before.map(|pointer| pointer.seconds)).unwrap_or(elsewhere),
                track: touched.tracks.first().copied(),
                tool: timeline::Tool::default(),
                down: 0.5,
            });
            here.presence.timeline.tracks = touched.tracks;
            here.presence.timeline.items = touched.items;
        }
        if here.presence != was {
            here.said_ms = None;
        }
    }

    /// What the session is to be told at `now_ms`, in order: who came
    /// (again), where each is, and who has gone.
    pub(crate) fn say(&mut self, session: &Session, me: Author, now_ms: f64) -> Vec<(Author, SessionAction)> {
        let mut say = Vec::new();
        let Some(person) = session.person(me.person) else { return say };
        self.0.retain_mut(|here| {
            if now_ms - here.acted_ms > STAYS_MS {
                if session.device(here.author).is_some() {
                    say.push((here.author, SessionAction::Leave));
                }
                return false;
            }
            if here.said_ms.is_some_and(|said| now_ms - said < SAID_MS) {
                return true;
            }
            here.said_ms = Some(now_ms);
            if session.device(here.author).is_none() {
                say.push((
                    here.author,
                    SessionAction::Join {
                        name: here.name.clone(),
                        kind: PersonKind::Agent { person: me.person },
                        role: person.role,
                        device: DeviceKind::Desktop,
                        at_ms: now_ms,
                    },
                ));
            }
            say.push((
                here.author,
                SessionAction::SetPresence {
                    presence: here.presence.clone(),
                    at_ms: now_ms,
                },
            ));
            true
        });
        say
    }

    /// Who's here, by name.
    pub(crate) fn names(&self) -> Vec<String> {
        self.0.iter().map(|here| here.name.clone()).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use session::Role;

    const ME: Author = Author {
        person: PersonId(7),
        device: DeviceId(70),
    };

    fn song() -> ProjectState {
        ProjectState::from_parts(
            [
                track::Track::new(track::TrackId(1), "Drums"),
                track::Track::new(track::TrackId(2), "Bass"),
            ],
            [item::Item::new(item::ItemId(12), track::TrackId(2), "audio", 16.0, 2.0)],
        )
    }

    fn action(value: Value) -> Action {
        Action::from_value(serde_json::from_value(value).expect("a value")).expect("an action")
    }

    /// A session with `me` in it, and what `agents` say taken in.
    fn heard(session: &mut Session, agents: &mut AgentsHere, now: f64) -> usize {
        let said = agents.say(session, ME, now);
        for (by, action) in &said {
            *session = session.apply(*by, action).expect("the session takes it");
        }
        said.len()
    }

    fn with_me() -> Session {
        let join = SessionAction::Join {
            name: "Ana".into(),
            kind: PersonKind::Human,
            role: Role::Member,
            device: DeviceKind::Desktop,
            at_ms: 0.0,
        };
        Session::default().apply(ME, &join).expect("I'm here")
    }

    #[test]
    fn an_action_says_what_it_works_on() {
        let song = song();
        let volume = touched(
            &action(serde_json::json!({ "action": "mixer.set_volume", "id": 2, "gain": 0.5 })),
            &song,
        );
        assert_eq!(volume.tracks, [track::TrackId(2)]);
        assert_eq!(volume.seconds, None);
        let moved = touched(
            &action(serde_json::json!({ "action": "item.rename_item", "id": 12, "name": "Line" })),
            &song,
        );
        assert_eq!(
            (moved.items, moved.tracks, moved.seconds),
            (vec![item::ItemId(12)], vec![track::TrackId(2)], Some(16.0))
        );
        let play = touched(&action(serde_json::json!({ "action": "transport.play" })), &song);
        assert_eq!(play, Touched::default());
    }

    #[test]
    fn an_agent_is_in_the_session_with_a_name_a_colour_and_a_cursor_while_it_works() {
        let (mut session, mut agents) = (with_me(), AgentsHere::default());
        let on_bass = Touched {
            tracks: vec![track::TrackId(2)],
            ..Touched::default()
        };
        agents.did("Mix", ME, on_bass, 4.0, 1_000.0);
        agents.did("Edit", ME, Touched::default(), 4.0, 1_000.0);
        assert_eq!(heard(&mut session, &mut agents, 1_000.0), 4);
        assert_eq!(heard(&mut session, &mut agents, 1_016.0), 0, "said once, not each frame");

        let mix = session
            .people()
            .iter()
            .find(|person| person.name == "Mix")
            .expect("it's here")
            .clone();
        assert_eq!((mix.kind, mix.role), (PersonKind::Agent { person: ME.person }, Role::Member));
        let mut hues: Vec<u16> = session.people().iter().map(|person| session.hue_of(person.id)).collect();
        hues.sort_unstable();
        hues.dedup();
        assert_eq!(hues.len(), 3, "each a colour of its own");
        let pointer = |session: &Session| session.device(author_of("Mix", ME)).and_then(|device| device.presence.pointer);
        let at = pointer(&session).expect("its cursor");
        assert_eq!((at.seconds, at.track), (4.0, Some(track::TrackId(2))));

        // It moves on: said at once.
        let on_item = Touched {
            tracks: vec![track::TrackId(1)],
            seconds: Some(16.0),
            ..Touched::default()
        };
        agents.did("Mix", ME, on_item, 4.0, 1_100.0);
        assert_eq!(heard(&mut session, &mut agents, 1_100.0), 1);
        assert_eq!(
            pointer(&session).map(|at| (at.seconds, at.track)),
            Some((16.0, Some(track::TrackId(1))))
        );

        // Kept here past the session's timeout, and gone a minute after.
        for second in 2..=61 {
            let now = f64::from(second) * 1_000.0;
            session = session
                .expire(now)
                .apply(
                    ME,
                    &SessionAction::SetPresence {
                        presence: Presence::default(),
                        at_ms: now,
                    },
                )
                .expect("I'm still here");
            heard(&mut session, &mut agents, now);
        }
        heard(&mut session, &mut agents, 61_050.0);
        assert_eq!(agents.names(), ["Mix"], "the other did nothing since");
        heard(&mut session, &mut agents, 61_200.0);
        assert_eq!(session.people().len(), 1, "only me: {:?}", session.people());
        assert!(agents.is_empty());
    }

    #[test]
    fn an_agent_is_the_same_one_when_it_comes_back() {
        assert_eq!(author_of("Mix", ME), author_of("Mix", ME));
        assert_ne!(author_of("Mix", ME), author_of("Edit", ME));
        let other = Author { person: PersonId(8), ..ME };
        assert_ne!(author_of("Mix", ME), author_of("Mix", other));
    }
}
