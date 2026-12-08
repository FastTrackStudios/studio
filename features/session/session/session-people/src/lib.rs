//! The people of a session as the arrangement draws them: each device
//! here as a [`Someone`] (who, their colour, their presence, how long
//! they've been idle), and this person. Between the session contract and
//! the arrangement's view model, so neither knows the other: editing the
//! session recompiles this and the windows, not the views.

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
        seat: seat_name(device.kind).to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
