//! What is taken from someone let in by a link: as much as whatever carries
//! their messages vouches for ([`Standing`]), whatever they say of themselves.

use std::sync::Arc;

use carrier::{PeerId, Standing};
use session::{Author, DeviceId, PersonId, PersonKind, Role, SessionAction};
use session_link::frame::Said;
use sync::Update;

/// Tells whether all an update adds to our copy was done by the device given.
pub type Own = Arc<dyn Fn(PeerId, &Update) -> bool + Send + Sync>;

/// Marks a person let in by a link. A member's number never has it, so a
/// guest is nobody's other device, whoever comes first.
pub const GUEST: u64 = 1 << 63;

/// How long until a guest is told again what they lack.
pub const TOLD_MS: f64 = 500.0;

/// The most of a name that's taken.
const NAME: usize = 60;

/// `name` as the others see it: a guest's always says so.
fn shown(name: &str) -> String {
    match name.trim() {
        "" | "Guest" => "Guest".to_owned(),
        name => format!("{} (guest)", name.chars().take(NAME).collect::<String>()),
    }
}

/// What a guest does in the session: come, go, say where they are and whom
/// they follow, in the
/// role their link gives, as one person, named and shown as a guest.
pub fn held(standing: Standing, from: PeerId, said: Said) -> Said {
    let role = if standing == Standing::Edits { Role::Member } else { Role::Guest };
    let actions = said.actions.into_iter().filter_map(|action| match action {
        SessionAction::Join { name, device, at_ms, .. } => Some(SessionAction::Join {
            name: shown(&name),
            kind: PersonKind::Human,
            role,
            device,
            at_ms,
        }),
        SessionAction::Leave | SessionAction::SetPresence { .. } | SessionAction::Follow { .. } => Some(action),
        _ => None,
    });
    Said {
        by: Author {
            person: PersonId(from.0 | GUEST),
            device: DeviceId(from.0),
        },
        actions: actions.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::shown;

    #[test]
    fn a_guests_name_always_says_so() {
        assert_eq!(shown(" Guest "), "Guest");
        assert_eq!(shown(""), "Guest");
        assert_eq!(shown("Person 1"), "Person 1 (guest)");
    }
}
