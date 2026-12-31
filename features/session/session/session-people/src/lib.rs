//! The people of a session as the arrangement draws them: each device
//! here as a [`Someone`] (who, their colour, their presence, how long
//! they've been idle), and this person. Between the session contract and
//! the arrangement's view model, so neither knows the other: editing the
//! session recompiles this and the windows, not the views.

use session::claims::{Claim, Strength, Target};
use timeline::Spot;
use timeline_view_model::people::{IDLE_AFTER, Someone, initials};

/// When each person's presence last changed, by key: what makes someone
/// idle (being heard from, a heartbeat, isn't doing anything).
#[derive(Debug, Clone, Default)]
pub struct Seen(Vec<(String, session::Presence, f64)>);

impl Seen {
    /// How long `key`'s presence has been `presence`, in seconds at
    /// `now_ms`; a change starts the count again.
    pub fn idle(&mut self, key: &str, presence: &session::Presence, now_ms: f64) -> f64 {
        match self.0.iter_mut().find(|(seen, _, _)| seen == key) {
            Some((_, was, since)) => {
                if was != presence {
                    *was = presence.clone();
                    *since = now_ms;
                }
                ((now_ms - *since) / 1000.0).max(0.0)
            }
            None => {
                self.0.push((key.to_owned(), presence.clone(), now_ms));
                0.0
            }
        }
    }

    /// Forget whoever isn't among `keys` any more.
    pub fn keep(&mut self, keys: &[String]) {
        self.0.retain(|(key, _, _)| keys.contains(key));
    }
}

fn role_name(role: session::Role) -> &'static str {
    match role {
        session::Role::Leader => "leader",
        session::Role::Member => "member",
        session::Role::Guest => "guest",
    }
}

fn seat_name(kind: session::DeviceKind) -> &'static str {
    match kind {
        session::DeviceKind::Desktop => "desktop",
        session::DeviceKind::Browser => "browser",
        session::DeviceKind::Phone => "phone",
        session::DeviceKind::Engine => "engine",
    }
}

/// One device of the session as someone the arrangement draws.
#[must_use]
pub fn someone(session: &session::Session, device: &session::Device, is_me: bool, idle_seconds: f64) -> Someone {
    let author = device.author;
    let person = session.person(author.person);
    let name = person.map_or_else(String::new, |person| person.name.clone());
    let following = session
        .follows(author.person)
        .and_then(|leader| session.person(leader))
        .map_or_else(String::new, |leader| leader.name.clone());
    let presence = &device.presence;
    Someone {
        key: format!("{}-{}", author.person.0, author.device.0),
        initials: initials(&name),
        name,
        role: person.map_or("", |person| role_name(person.role)).to_owned(),
        seat: match session.seat_of(author.person) {
            Some(seat) => seat.name.clone(),
            None => seat_name(device.kind).to_owned(),
        },
        hue: session.hue_of(author.person),
        is_me,
        idle_seconds,
        following,
        presence: presence.timeline.clone(),
        pointer: presence.pointer.map(|pointer| {
            (
                Spot {
                    seconds: pointer.seconds,
                    track: pointer.track,
                    down: pointer.down,
                },
                pointer.tool,
            )
        }),
        gesture: presence.gesture.clone(),
        looking: device.presence.looking.map(|at| timeline::Range {
            start: at.from,
            end: at.to,
        }),
    }
}

/// Everyone in `session` but `me`, as the arrangement draws them, idle by
/// what `seen` remembers at `now_ms`.
#[must_use]
pub fn others(session: &session::Session, me: session::Author, now_ms: f64, seen: &mut Seen) -> Vec<Someone> {
    let others: Vec<Someone> = session
        .devices()
        .iter()
        .filter(|device| device.author != me && device.kind != session::DeviceKind::Engine)
        .map(|device| {
            let key = format!("{}-{}", device.author.person.0, device.author.device.0);
            // Whole steps of ten seconds once idle, none before: a page
            // redraws when someone goes idle, not every frame after.
            let idle = seen.idle(&key, &device.presence, now_ms);
            let idle = if idle < IDLE_AFTER { 0.0 } else { (idle / 10.0).floor() * 10.0 };
            someone(session, device, false, idle)
        })
        .collect();
    seen.keep(&others.iter().map(|someone| someone.key.clone()).collect::<Vec<_>>());
    others
}

/// This person, as their own pages draw them (their presence is the
/// window's timeline's, not what the session last heard).
#[must_use]
pub fn me(session: &session::Session, me: session::Author) -> Someone {
    let name = session.person(me.person).map_or_else(String::new, |person| person.name.clone());
    Someone {
        key: format!("{}-{}", me.person.0, me.device.0),
        initials: initials(&name),
        role: session.person(me.person).map_or("", |person| role_name(person.role)).to_owned(),
        seat: session.device(me).map_or("", |device| seat_name(device.kind)).to_owned(),
        hue: session.hue_of(me.person),
        is_me: true,
        name,
        ..Someone::default()
    }
}

/// The others in the session as a list of people, each to follow.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Here {
    pub others: Vec<Other>,
    /// Whether this person may bring everyone to where they look.
    pub may_gather: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Other {
    pub id: session::PersonId,
    pub name: String,
    pub hue: u16,
    /// This person follows them.
    pub followed: bool,
    pub follows_me: bool,
    /// They show an arrangement to follow.
    pub looks: bool,
    /// What they're working on.
    pub claim: Option<Claimed>,
}

/// Something one person is working on, for the others.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Claimed {
    pub what: Target,
    /// In words, after their name.
    pub doing: &'static str,
    /// Nobody else changes it now, and this person may end that.
    pub may_end: bool,
}

/// What working on `what` is, after a name: `Ben is changing the tempo`.
#[must_use]
pub const fn doing(what: Target) -> &'static str {
    match what {
        Target::Item { .. } => "is working on an item",
        Target::Effect { .. } => "has an effect open",
        Target::Track { .. } => "is working on a track",
        Target::Tempo => "is changing the tempo",
        Target::Key => "is changing the key",
        Target::Session => "is changing the whole song",
    }
}

/// `why` with the name of who is meant, when it's for what somebody else
/// works on.
#[must_use]
pub fn in_words(session: &session::Session, why: &session::SessionError) -> Option<String> {
    let name = |person| session.person(person).map_or("Somebody else", |person| person.name.as_str());
    match why {
        session::SessionError::Held { by } => Some(format!("{} is holding this control.", name(*by))),
        session::SessionError::Claimed { by, what } => Some(format!("{} {}. Try again when they're done.", name(*by), doing(*what))),
        _ => None,
    }
}

/// The one of `person`'s claims that keeps the others out, or else what they
/// do now.
fn claimed(session: &session::Session, me: session::PersonId, person: session::PersonId) -> Option<Claimed> {
    let hard = |claim: &Claim| claim.strength == Strength::Hard;
    let claim = session.claims_of(person).find(hard).or_else(|| session.claims_of(person).next())?;
    let leads = session.leader().is_none_or(|leader| leader == me);
    Some(Claimed {
        what: claim.what,
        doing: doing(claim.what),
        may_end: hard(&claim) && leads && session.allows(me, session::Permission::Edit),
    })
}

/// Who else is in `session`, for its person `me`.
#[must_use]
pub fn here(session: &session::Session, me: session::PersonId) -> Here {
    let is_engine = |person: session::PersonId| session.devices_of(person).all(|device| device.kind == session::DeviceKind::Engine);
    let others: Vec<Other> = session
        .people()
        .iter()
        .filter(|person| person.id != me && person.kind == session::PersonKind::Human && !is_engine(person.id))
        .map(|person| Other {
            id: person.id,
            name: person.name.clone(),
            hue: session.hue_of(person.id),
            followed: session.follows(me) == Some(person.id),
            follows_me: session.follows(person.id) == Some(me),
            looks: session.looks(person.id).is_some(),
            claim: claimed(session, me, person.id),
        })
        .collect();
    Here {
        may_gather: !others.is_empty() && session.allows(me, session::Permission::Transport),
        others,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_others_are_listed_without_engines_and_a_guest_gathers_nobody() {
        use session::{Author, DeviceId, DeviceKind, PersonId, PersonKind, Role, SessionAction};
        let author = |n: u64| Author {
            person: PersonId(n),
            device: DeviceId(n),
        };
        let join = |n: u64, role, device| SessionAction::Join {
            name: format!("P{n}"),
            kind: PersonKind::Human,
            role,
            device,
            at_ms: 0.0,
        };
        let mut session = session::Session::default();
        for (n, role, device) in [
            (1, Role::Leader, DeviceKind::Desktop),
            (2, Role::Guest, DeviceKind::Phone),
            (3, Role::Member, DeviceKind::Engine),
        ] {
            session = session.apply(author(n), &join(n, role, device)).expect("joins");
        }
        session = session.apply(author(1), &SessionAction::Gather).expect("they lead");
        let mine = here(&session, PersonId(1));
        assert_eq!(
            mine.others.iter().map(|other| (other.id.0, other.follows_me)).collect::<Vec<_>>(),
            [(2, true)]
        );
        assert!(mine.may_gather);
        let guests = here(&session, PersonId(2));
        assert!(guests.others[0].followed && !guests.may_gather);
    }

    #[test]
    fn idle_counts_from_the_last_change_not_the_last_word() {
        let mut seen = Seen::default();
        let mut presence = session::Presence::default();
        assert_eq!(seen.idle("1-1", &presence, 1_000.0), 0.0);
        assert_eq!(seen.idle("1-1", &presence, 31_000.0), 30.0, "heard again, nothing changed");
        presence.timeline.edit_cursor = 2.0;
        assert_eq!(seen.idle("1-1", &presence, 32_000.0), 0.0, "a change starts the count again");
        seen.keep(&[]);
        assert_eq!(seen.idle("1-1", &presence, 90_000.0), 0.0, "forgotten when gone");
    }

    /// The overview strip marks it (`arrangement-overview`).
    #[test]
    fn where_someone_looks_is_told_until_they_show_no_arrangement() {
        let looks = |looking| {
            let device = session::Device {
                author: session::Author {
                    person: session::PersonId(2),
                    device: session::DeviceId(1),
                },
                kind: session::DeviceKind::Desktop,
                presence: session::Presence {
                    looking,
                    ..session::Presence::default()
                },
                heard_ms: 0.0,
                did_ms: 0.0,
                broken: Vec::new(),
            };
            someone(&session::Session::default(), &device, false, 0.0).looking
        };
        let shown = session::follow::Looking { from: 4.0, to: 12.0 };
        assert_eq!(looks(Some(shown)), Some(timeline::Range { start: 4.0, end: 12.0 }));
        assert_eq!(looks(None), None);
    }
}
