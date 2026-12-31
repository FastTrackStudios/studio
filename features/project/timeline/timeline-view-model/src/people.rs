//! The people in the arrangement, as it draws them: who each is (name,
//! initials, role, colour) and what each is doing (their presence, their
//! pointer and the tool it holds, the gesture they're in the middle of).
//! This person is one of them, `is_me`: their own selection and someone
//! else's are drawn by the same theme pages, which decide how each looks
//! (daw-lite's one `TimeBand` for both, with `mine`).
//!
//! Everything here is in the document's units; the view places it.

use item::ItemId;
use timeline::{Gesture, Presence, Range, Spot, Tool};
use track::TrackId;

/// How long someone may do nothing before they're idle, in seconds.
pub const IDLE_AFTER: f64 = 60.0;

/// One person, on one device.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Someone {
    /// Theirs alone, the same on every update: their person and device.
    pub key: String,
    pub name: String,
    pub initials: String,
    /// What they do here (`producer`, `engineer`…).
    pub role: String,
    /// Where they sit (`desktop`, `tablet`, `phone`…).
    pub seat: String,
    /// Their colour round the wheel, 0 to 359: the session's.
    pub hue: u16,
    pub is_me: bool,
    /// How long since what they're doing last changed, in seconds.
    pub idle_seconds: f64,
    /// Whom they follow, by name, or empty.
    pub following: String,
    pub presence: Presence,
    /// Where their pointer is over the arrangement, and the tool it holds.
    pub pointer: Option<(Spot, Tool)>,
    /// What they're in the middle of.
    pub gesture: Option<Gesture>,
    /// The stretch of the song their arrangement shows.
    pub looking: Option<Range>,
}

impl Someone {
    /// Whether they've done anything lately.
    #[must_use]
    pub fn active(&self) -> bool {
        self.idle_seconds < IDLE_AFTER
    }

    /// Them without their pointer and view: what the selections layer draws,
    /// so a pointer moving or a scroll redraws only its own.
    #[must_use]
    pub fn without_pointer(&self) -> Someone {
        Someone {
            pointer: None,
            looking: None,
            ..self.clone()
        }
    }
}

/// A name's initials: the first letter of its first two words, or its
/// first two letters when it's one word ("Sam Lee" is SL, "Cody" CO).
#[must_use]
pub fn initials(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let letters: String = match words.as_slice() {
        [] => String::new(),
        [one] => one.chars().take(2).collect(),
        [first, second, ..] => first.chars().take(1).chain(second.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

/// A tool's name, as a theme page reads it (`pointer.tool`).
#[must_use]
pub fn tool_name(tool: Tool) -> &'static str {
    match tool {
        Tool::Pointer => "pointer",
        Tool::Razor => "razor",
        Tool::Move => "move",
        Tool::Trim => "trim",
        Tool::Fade => "fade",
        Tool::Slip => "slip",
        Tool::Marquee => "marquee",
        Tool::Time => "time",
        Tool::Swipe => "swipe",
    }
}

/// An item someone else is dragging, or that goes along with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InHand {
    pub item: ItemId,
    /// Whose hand it's in: their name, and their key.
    pub by: String,
    pub key: String,
}

/// The items in anyone's hand among `others`: the one they drag and, when
/// it's selected, the rest of their selection with it.
#[must_use]
pub fn in_hand(others: &[Someone]) -> Vec<InHand> {
    others
        .iter()
        .filter_map(|one| match one.gesture {
            Some(Gesture::Item { item, .. }) => Some((one, item)),
            _ => None,
        })
        .flat_map(|(one, item)| {
            let along: &[ItemId] = if one.presence.items.contains(&item) {
                &one.presence.items
            } else {
                &[]
            };
            let rest = along.iter().copied().filter(move |other| *other != item);
            std::iter::once(item).chain(rest).map(|item| InHand {
                item,
                by: one.name.clone(),
                key: one.key.clone(),
            })
        })
        .collect()
}

/// A razor area someone has, or is drawing (`drawing`): a stretch of one
/// track.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RazorShown {
    pub track: TrackId,
    pub range: Range,
    pub drawing: bool,
}

/// The tracks from `a` to `b` in `order`, both included, whichever comes
/// first; none when either isn't there.
#[must_use]
pub fn between(order: &[TrackId], a: Option<TrackId>, b: Option<TrackId>) -> Vec<TrackId> {
    let (Some(a), Some(b)) = (
        a.and_then(|a| order.iter().position(|t| *t == a)),
        b.and_then(|b| order.iter().position(|t| *t == b)),
    ) else {
        return Vec::new();
    };
    order[a.min(b)..=a.max(b)].to_vec()
}

/// Their razor areas as they'd be drawn now: the ones they have (moved
/// along while they drag them), and the ones a razor drag would make
/// across every track from one corner to the other (`order`: the tracks
/// top to bottom).
#[must_use]
pub fn razors(order: &[TrackId], someone: &Someone) -> Vec<RazorShown> {
    let moving = match someone.gesture {
        Some(Gesture::MoveRazor { by, .. }) => Some(by),
        _ => None,
    };
    let mut shown: Vec<RazorShown> = someone
        .presence
        .razor
        .iter()
        .map(|area| {
            let by = moving.unwrap_or(0.0);
            RazorShown {
                track: area.track,
                range: Range {
                    start: area.range.start + by,
                    end: area.range.end + by,
                },
                drawing: moving.is_some(),
            }
        })
        .collect();
    if let Some(Gesture::Razor { from, to }) = &someone.gesture {
        let range = Range {
            start: from.seconds.min(to.seconds),
            end: from.seconds.max(to.seconds),
        };
        shown.extend(
            between(order, from.track, to.track.or(from.track))
                .into_iter()
                .map(|track| RazorShown {
                    track,
                    range,
                    drawing: true,
                }),
        );
    }
    shown
}

/// Their time selection as it would be drawn now: the one being dragged,
/// else the one they have.
#[must_use]
pub fn time_selection(someone: &Someone) -> Option<(Range, bool)> {
    match &someone.gesture {
        Some(Gesture::Time { range }) => Some((*range, true)),
        _ => someone.presence.time_selection.map(|range| (range, false)),
    }
}

/// The items they've selected.
#[must_use]
pub fn selected_items(someone: &Someone) -> &[ItemId] {
    &someone.presence.items
}

#[cfg(test)]
mod tests {
    use super::*;
    use timeline::RazorArea;

    const GUITAR: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);

    const ORDER: &[TrackId] = &[GUITAR, BASS];

    fn spot(seconds: f64, track: TrackId) -> Spot {
        Spot {
            seconds,
            track: Some(track),
            down: 0.5,
        }
    }

    #[test]
    fn initials_are_two_letters_from_one_word_or_two() {
        assert_eq!(initials("Sam Lee"), "SL");
        assert_eq!(initials("cody"), "CO");
        assert_eq!(initials("Ana Maria Ruiz"), "AM");
        assert_eq!(initials(""), "");
    }

    #[test]
    fn an_item_dragged_is_in_that_persons_hand_with_what_goes_along() {
        let gesture = |item| {
            Some(Gesture::Item {
                item: ItemId(item),
                how: timeline::Reshape::Move,
                track: BASS,
                start: 1.0,
                end: 2.0,
                fade_in: 0.0,
                fade_out: 0.0,
            })
        };
        let mut sam = Someone {
            key: "2-1".into(),
            name: "Sam".into(),
            gesture: gesture(7),
            ..Someone::default()
        };
        let ids = |one: &Someone| {
            in_hand(std::slice::from_ref(one))
                .into_iter()
                .map(|held| held.item.0)
                .collect::<Vec<_>>()
        };
        sam.presence.items = vec![ItemId(3), ItemId(7)];
        assert_eq!(ids(&sam), [7, 3]);
        sam.presence.items = vec![ItemId(3)];
        assert_eq!(ids(&sam), [7], "dragged without the selection");
        sam.gesture = None;
        assert!(ids(&sam).is_empty(), "let go");
    }

    #[test]
    fn idle_after_a_minute_of_nothing() {
        let mut sam = Someone {
            idle_seconds: 59.0,
            ..Someone::default()
        };
        assert!(sam.active());
        sam.idle_seconds = 61.0;
        assert!(!sam.active());
    }

    #[test]
    fn razor_areas_being_drawn_cross_every_track_between_the_corners_and_moved_ones_follow_the_drag() {
        let drawing = Someone {
            gesture: Some(Gesture::Razor {
                from: spot(4.0, GUITAR),
                to: spot(2.0, BASS),
            }),
            ..Someone::default()
        };
        assert_eq!(
            razors(ORDER, &drawing),
            vec![
                RazorShown {
                    track: GUITAR,
                    range: Range { start: 2.0, end: 4.0 },
                    drawing: true
                },
                RazorShown {
                    track: BASS,
                    range: Range { start: 2.0, end: 4.0 },
                    drawing: true
                }
            ]
        );
        let mut moving = Someone {
            gesture: Some(Gesture::MoveRazor { by: 1.5, copy: false }),
            ..Someone::default()
        };
        moving.presence.razor = vec![RazorArea {
            track: BASS,
            range: Range { start: 1.0, end: 2.0 },
        }];
        assert_eq!(
            razors(ORDER, &moving),
            vec![RazorShown {
                track: BASS,
                range: Range { start: 2.5, end: 3.5 },
                drawing: true
            }]
        );
        moving.gesture = None;
        assert_eq!(
            razors(ORDER, &moving),
            vec![RazorShown {
                track: BASS,
                range: Range { start: 1.0, end: 2.0 },
                drawing: false
            }]
        );
    }

    #[test]
    fn a_time_selection_being_dragged_shows_instead_of_the_one_they_have() {
        let mut sam = Someone::default();
        sam.presence.time_selection = Some(Range { start: 1.0, end: 2.0 });
        assert_eq!(time_selection(&sam), Some((Range { start: 1.0, end: 2.0 }, false)));
        sam.gesture = Some(Gesture::Time {
            range: Range { start: 5.0, end: 6.0 },
        });
        assert_eq!(time_selection(&sam), Some((Range { start: 5.0, end: 6.0 }, true)));
    }
}
