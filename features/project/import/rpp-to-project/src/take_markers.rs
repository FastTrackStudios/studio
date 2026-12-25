//! A take's markers (`TKM`), where REAPER keeps a take's rating too: a
//! marker named `:)` to `:)))))`, or `:(`, over the stretch it rates.

use comping::Comping;
use item::{Item, Rating, Take, TakeMarker, TakeMarkerId};

use crate::{Notes, Place, SourceType, What, carry, playing_take, section};

/// What a take's markers say of the part of its source the item plays.
#[derive(Debug, PartialEq)]
struct Read {
    /// What most of it is rated.
    rating: Option<Rating>,
    /// The others: the named ones, and the ratings of smaller parts of it.
    left: Vec<rpp::TakeMarker>,
}

/// `markers` of a take whose item plays its source from `start` to `end`.
/// A rating counts for as far as it reaches; one that doesn't say how far,
/// to the next one. One of a part the item doesn't play is another item's:
/// a split leaves every marker on both.
fn read(markers: &[rpp::TakeMarker], start: f64, end: f64) -> Read {
    let next = |from: f64| {
        markers
            .iter()
            .filter(|marker| marker.position > from && Rating::from_marker_name(&marker.name).is_some())
            .map(|marker| marker.position)
            .fold(end, f64::min)
    };
    // How much of what's played each marker rates; none for a named one.
    let rated = markers.iter().map(|marker| {
        let rating = Rating::from_marker_name(&marker.name)?;
        let to = match marker.length {
            Some(length) if length > 0.0 => marker.position + length,
            // One before what's played isn't seen there.
            _ if marker.position < start - 1e-6 => start,
            _ => next(marker.position),
        };
        Some((rating, (to.min(end) - marker.position.max(start)).max(0.0)))
    });
    let rated: Vec<Option<(Rating, f64)>> = rated.collect();
    let covered = |rating: Rating| -> f64 {
        rated
            .iter()
            .flatten()
            .filter(|(other, _)| *other == rating)
            .map(|(_, seconds)| seconds)
            .sum()
    };
    let rating = rated
        .iter()
        .flatten()
        .map(|(rating, _)| *rating)
        .find(|rating| covered(*rating) > (end - start) / 2.0);
    let left = markers
        .iter()
        .zip(&rated)
        .filter(|(_, rated)| rated.is_none_or(|(of, seconds)| seconds > 1e-3 && Some(of) != rating))
        .map(|(marker, _)| marker.clone())
        .collect();
    Read { rating, left }
}

/// Every take of `from`, its rating and its markers put on the take of
/// `item` it became: the lane of the item's own comping (`takes`), or the
/// track's lane the item is on.
pub(crate) fn carry(from: &rpp::Item, item: &mut Item, takes: Option<&Comping>, place: &Place, notes: &mut Notes) {
    let playing = playing_take(from);
    for (n, take) in from.takes.iter().enumerate().filter(|(_, take)| !take.markers.is_empty()) {
        let plays = playing.is_some_and(|playing| std::ptr::eq(playing, take));
        let rate = take.playrate.as_ref().map_or(1.0, |playrate| playrate.rate);
        let read = read(&take.markers, take.slip_offset, take.slip_offset + from.length * rate);
        let count = read.left.len();
        if read.rating.is_none() && count == 0 {
            continue;
        }
        let lane = match takes {
            Some(takes) => takes.lanes().get(n).map(|lane| lane.id),
            None => item.lane.filter(|_| plays),
        };
        let Some(lane) = lane else {
            // No lane, so nowhere to keep a rating or a mark.
            notes.add(
                place,
                What::TakeMarkers {
                    count: take.markers.len(),
                    kept: false,
                },
            );
            continue;
        };
        if count > 0 {
            notes.add(place, What::TakeMarkers { count, kept: true });
        }
        let at = in_content(take);
        let mut markers: Vec<TakeMarker> = (1..)
            .zip(read.left)
            .map(|(id, marker)| TakeMarker {
                id: TakeMarkerId(id),
                at: at(marker.position).max(0.0),
                name: marker.name,
                color: carry::color(marker.color),
            })
            .collect();
        markers.sort_by(|a, b| a.at.total_cmp(&b.at));
        let of = match item.takes.binary_search_by_key(&lane, |take| take.lane) {
            Ok(of) => of,
            Err(of) => {
                item.takes.insert(of, Take::new(lane, item.offset, item.data.clone()));
                of
            }
        };
        (item.takes[of].rating, item.takes[of].markers) = (read.rating, markers);
    }
}

/// Where a place in `take`'s source is in the content an item plays: the
/// media file, which a section is only a part of.
fn in_content(take: &rpp::types::item::Take) -> impl Fn(f64) -> f64 + use<> {
    let section = take
        .source
        .as_ref()
        .filter(|source| source.source_type == SourceType::Section)
        .and_then(|source| section::read(&source.raw_content))
        .map(|(section, _)| section);
    move |at| match &section {
        Some(section) if section.reversed() && section.length > 0.0 => section.start + section.length - at,
        Some(section) => section.start + at,
        None => at,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn marker(position: f64, name: &str, length: Option<f64>) -> rpp::TakeMarker {
        rpp::TakeMarker {
            position,
            name: name.into(),
            color: 0,
            length,
        }
    }

    #[test]
    fn most_of_what_is_played_gives_the_rating() {
        let whole = marker(2.0, ":)))", Some(4.0));
        assert_eq!(
            read(&[whole], 2.0, 6.0),
            Read {
                rating: Some(Rating::Up(3)),
                left: vec![]
            }
        );
        // A small part rated is no rating of the take, and stays a marker.
        let part = marker(2.0, ":(", Some(0.5));
        assert_eq!(
            read(&[part.clone()], 2.0, 6.0),
            Read {
                rating: None,
                left: vec![part.clone()]
            }
        );
        let rest = marker(2.5, ":)", Some(3.5));
        assert_eq!(
            read(&[part.clone(), rest], 2.0, 6.0),
            Read {
                rating: Some(Rating::Up(1)),
                left: vec![part]
            }
        );
    }

    #[test]
    fn a_rating_with_no_length_reaches_the_next_and_one_off_the_item_is_not_its_own() {
        let marks = [
            marker(1.0, ":)))", None),
            marker(2.0, ":(", None),
            marker(3.0, ":(", None),
            marker(5.0, ":)", None),
        ];
        assert_eq!(
            read(&marks, 2.0, 5.0),
            Read {
                rating: Some(Rating::Down),
                left: vec![]
            }
        );
        // A named marker stays with the take, wherever the item is cut.
        let named = marker(9.0, "verse", None);
        assert_eq!(
            read(&[named.clone()], 2.0, 5.0),
            Read {
                rating: None,
                left: vec![named]
            }
        );
    }
}
