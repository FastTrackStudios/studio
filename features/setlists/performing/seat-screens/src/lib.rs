//! Who sits where, and what their screen opens on.
//!
//! - [`offered`]: the seats there are to give: tonight's lineup's, or every
//!   seat there's a word for.
//! - [`to_seat`]: who of those here the lineup has a seat for and hasn't
//!   one yet. A sub isn't in it: somebody gives them theirs.
//! - [`opens_on`]: the screen a seat needs.
//!
//! A seat opens a screen and nothing else: it gives nobody any right, so a
//! name is enough to find whose it is.

#[cfg(test)]
mod tests;

use people::{Family, SeatId};
use session::{PersonId, PersonKind, Seat, Session};
use setlist::Lineup;

/// The screens a seat can need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// The chart alone, following the song.
    MusicStand,
    /// The chart over the lyrics.
    ChartAndLyrics,
    /// The chart over the song, with the transport: who leads the band.
    Charts,
    Mixer,
    Lights,
    Video,
}

/// The screen `seat` needs, by its id; none where no one screen is its:
/// what's open stays.
pub fn opens_on(seat: &str) -> Option<Screen> {
    let known = people::seat(&SeatId::new(seat))?;
    Some(match (known.family, seat) {
        (_, "worship-leader" | "lyrics") | (Family::Vocals, _) => Screen::ChartAndLyrics,
        (Family::Direction, _) => Screen::Charts,
        (Family::Tech, "foh" | "monitors" | "stream") => Screen::Mixer,
        (Family::Tech, "lights") => Screen::Lights,
        (Family::Tech, "video") => Screen::Video,
        (Family::Tech | Family::Other, _) => return None,
        (Family::Guitar | Family::Bass | Family::Drums | Family::Keys | Family::Strings | Family::Brass | Family::Winds, _) => {
            Screen::MusicStand
        }
    })
}

/// The seats to choose from: `lineup`'s, in its order, or all there are
/// where the set has none.
pub fn offered(lineup: &Lineup) -> Vec<Seat> {
    if lineup.positions.is_empty() {
        let all = people::seats().into_iter();
        return all
            .map(|seat| Seat {
                id: seat.id.0,
                name: seat.name,
            })
            .collect();
    }
    lineup.positions.iter().map(seat_of).collect()
}

fn seat_of(position: &setlist::Position) -> Seat {
    Seat {
        id: position.seat.0.clone(),
        name: position.name(),
    }
}

/// Who of those here `lineup` has a seat for, by name, and hasn't one: each
/// with the first it has for them.
pub fn to_seat(lineup: &Lineup, session: &Session) -> Vec<(PersonId, Seat)> {
    let here = session.people().iter();
    here.filter(|person| person.kind == PersonKind::Human && session.seat_of(person.id).is_none())
        .filter_map(|person| {
            let key = people::key_for(&person.name);
            let position = lineup.positions.iter().find(|position| position.has(&key))?;
            Some((person.id, seat_of(position)))
        })
        .collect()
}
