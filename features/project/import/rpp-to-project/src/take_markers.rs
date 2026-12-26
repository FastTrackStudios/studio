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
    /// Keep the source ranges even for marks that set the overall rating.
    markers: Vec<rpp::TakeMarker>,
}

/// `markers` of a take whose item plays its source from `start` to `end`.
/// A rating counts for as far as it reaches; one with no length marks a
/// place, not the take.
fn read(markers: &[rpp::TakeMarker], start: f64, end: f64) -> Read {
    // How much of what's played each marker rates.
    let rated = |marker: &rpp::TakeMarker| {
        let rating = Rating::from_marker_name(&marker.name)?;
        let to = marker.position + marker.length?;
        let seconds = to.min(end) - marker.position.max(start);
        (seconds > 0.0).then_some((rating, seconds))
    };
    let covered = |rating: Rating| -> f64 {
        markers
            .iter()
            .filter_map(rated)
            .filter(|(other, _)| *other == rating)
            .map(|(_, seconds)| seconds)
            .sum()
    };
    let rating = markers
        .iter()
        .filter_map(rated)
        .map(|(rating, _)| rating)
        .find(|rating| covered(*rating) > (end - start) / 2.0);
    Read {
        rating,
        markers: markers.to_vec(),
    }
}

/// Every take of `from`, its rating and its markers put on the take of
/// `item` it became: a lane of the item's own comping (`takes`), or the
/// track's lane the item is on. The playing one of several is the item
/// itself, which holds neither.
pub(crate) fn carry(from: &rpp::Item, item: &mut Item, takes: Option<&Comping>, place: &Place, notes: &mut Notes) {
    let playing = playing_take(from);
    for (n, take) in from
        .takes
        .iter()
        .enumerate()
        .filter(|(_, take)| !take.markers.is_empty() || take.take_color.and_then(carry::color).is_some())
    {
        let plays = playing.is_some_and(|playing| std::ptr::eq(playing, take));
        let rate = take.playrate.as_ref().map_or(1.0, |playrate| playrate.rate);
        let read = read(&take.markers, take.slip_offset, take.slip_offset + from.length * rate);
        let of = match takes {
            Some(takes) => takes
                .lanes()
                .get(n)
                .and_then(|lane| item.takes.iter().position(|take| take.lane == lane.id)),
            None => item.lane.filter(|_| plays).map(|lane| {
                item.takes.push(Take::new(lane, item.offset, item.data.clone()));
                item.takes.len() - 1
            }),
        };
        let Some(of) = of else {
            // The active source of a take stack lives on the item. Keep its
            // colour with that source without adding a second playable take.
            if plays && let Some(color) = take.take_color.and_then(carry::color) {
                item.data.insert("take_color".into(), item::KindValue::Number(f64::from(color)));
            }
            if take.markers.is_empty() {
                continue;
            }
            notes.add(
                place,
                What::TakeMarkers {
                    count: take.markers.len(),
                    kept: false,
                },
            );
            continue;
        };
        item.takes[of].color = take.take_color.and_then(carry::color);
        let at = in_content(take);
        let mut markers: Vec<TakeMarker> = (1..)
            .zip(read.markers)
            .map(|(id, marker)| TakeMarker {
                id: TakeMarkerId(id),
                at: at(marker.position)
                    .min(at(marker.position + marker.length.unwrap_or_default()))
                    .max(0.0),
                length: marker.length.filter(|length| length.is_finite() && *length >= 0.0),
                name: marker.name,
                color: carry::color(marker.color),
            })
            .collect();
        markers.sort_by(|a, b| a.at.total_cmp(&b.at));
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
            read(std::slice::from_ref(&whole), 2.0, 6.0),
            Read {
                rating: Some(Rating::Up(3)),
                markers: vec![whole]
            }
        );
        // A small part rated is no rating of the take, and stays a marker.
        let part = marker(2.0, ":(", Some(0.5));
        assert_eq!(
            read(&[part.clone()], 2.0, 6.0),
            Read {
                rating: None,
                markers: vec![part.clone()]
            }
        );
        let rest = marker(2.5, ":)", Some(3.5));
        assert_eq!(
            read(&[part.clone(), rest.clone()], 2.0, 6.0),
            Read {
                rating: Some(Rating::Up(1)),
                markers: vec![part, rest]
            }
        );
    }

    #[test]
    fn a_rating_of_a_place_is_a_mark_and_one_of_another_part_is_kept() {
        let place = marker(3.0, ":(", None);
        assert_eq!(
            read(std::slice::from_ref(&place), 2.0, 5.0),
            Read {
                rating: None,
                markers: vec![place.clone()]
            }
        );
        // A split leaves both halves with every marker.
        let (this, other) = (marker(2.0, ":)", Some(3.0)), marker(5.0, ":)", Some(4.0)));
        assert_eq!(
            read(&[this.clone(), place.clone(), other.clone()], 2.0, 5.0),
            Read {
                rating: Some(Rating::Up(1)),
                markers: vec![this, place, other]
            }
        );
    }
}
