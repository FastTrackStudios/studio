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
}

impl Someone {
    /// Whether they've done anything lately.
    #[must_use]
    pub fn active(&self) -> bool {
        self.idle_seconds < IDLE_AFTER
    }

    /// Them without their pointer: what the selections layer draws, so a
    /// pointer moving redraws only the pointers.
    #[must_use]
    pub fn without_pointer(&self) -> Someone {
        Someone { pointer: None, ..self.clone() }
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
    let (Some(a), Some(b)) = (a.and_then(|a| order.iter().position(|t| *t == a)), b.and_then(|b| order.iter().position(|t| *t == b))) else {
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
            RazorShown { track: area.track, range: Range { start: area.range.start + by, end: area.range.end + by }, drawing: moving.is_some() }
        })
        .collect();
    if let Some(Gesture::Razor { from, to }) = &someone.gesture {
        let range = Range { start: from.seconds.min(to.seconds), end: from.seconds.max(to.seconds) };
        shown.extend(between(order, from.track, to.track.or(from.track)).into_iter().map(|track| RazorShown { track, range, drawing: true }));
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
    let following = session.follows(author.person).and_then(|leader| session.person(leader)).map_or_else(String::new, |leader| leader.name.clone());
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
        pointer: presence.pointer.map(|pointer| (Spot { seconds: pointer.seconds, track: pointer.track, down: pointer.down }, pointer.tool)),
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
    use timeline::RazorArea;

    const GUITAR: TrackId = TrackId(1);
    const BASS: TrackId = TrackId(2);

    const ORDER: &[TrackId] = &[GUITAR, BASS];

    fn spot(seconds: f64, track: TrackId) -> Spot {
        Spot { seconds, track: Some(track), down: 0.5 }
    }

    #[test]
    fn initials_are_two_letters_from_one_word_or_two() {
        assert_eq!(initials("Sam Lee"), "SL");
        assert_eq!(initials("cody"), "CO");
        assert_eq!(initials("Ana Maria Ruiz"), "AM");
        assert_eq!(initials(""), "");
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

    #[test]
    fn idle_after_a_minute_of_nothing() {
        let mut sam = Someone { idle_seconds: 59.0, ..Someone::default() };
        assert!(sam.active());
        sam.idle_seconds = 61.0;
        assert!(!sam.active());
    }

    #[test]
    fn razor_areas_being_drawn_cross_every_track_between_the_corners_and_moved_ones_follow_the_drag() {
        let drawing = Someone { gesture: Some(Gesture::Razor { from: spot(4.0, GUITAR), to: spot(2.0, BASS) }), ..Someone::default() };
        assert_eq!(
            razors(ORDER, &drawing),
            vec![
                RazorShown { track: GUITAR, range: Range { start: 2.0, end: 4.0 }, drawing: true },
                RazorShown { track: BASS, range: Range { start: 2.0, end: 4.0 }, drawing: true }
            ]
        );
        let mut moving = Someone { gesture: Some(Gesture::MoveRazor { by: 1.5, copy: false }), ..Someone::default() };
        moving.presence.razor = vec![RazorArea { track: BASS, range: Range { start: 1.0, end: 2.0 } }];
        assert_eq!(razors(ORDER, &moving), vec![RazorShown { track: BASS, range: Range { start: 2.5, end: 3.5 }, drawing: true }]);
        moving.gesture = None;
        assert_eq!(razors(ORDER, &moving), vec![RazorShown { track: BASS, range: Range { start: 1.0, end: 2.0 }, drawing: false }]);
    }

    #[test]
    fn a_time_selection_being_dragged_shows_instead_of_the_one_they_have() {
        let mut sam = Someone::default();
        sam.presence.time_selection = Some(Range { start: 1.0, end: 2.0 });
        assert_eq!(time_selection(&sam), Some((Range { start: 1.0, end: 2.0 }, false)));
        sam.gesture = Some(Gesture::Time { range: Range { start: 5.0, end: 6.0 } });
        assert_eq!(time_selection(&sam), Some((Range { start: 5.0, end: 6.0 }, true)));
    }
}
