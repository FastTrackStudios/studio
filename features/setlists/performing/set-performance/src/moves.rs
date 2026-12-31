//! Moves within a song while it plays: where on its bar lines each one
//! lands, and where it goes. Plain sums over the song's sections, its tempo
//! map and the playhead; the [`Performer`](crate::Performer) has the engine
//! make them on the frame.

use tempo_map::{BarPosition, TempoMap};
use time::Seconds;

/// Two times closer than this, in seconds, are the same place.
const SAME: f64 = 1e-6;

/// One part of the song: a region.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub region: u64,
    pub name: String,
    pub start: f64,
    pub end: f64,
}

/// The song, and where it's played.
#[derive(Debug, Clone)]
pub struct Here {
    /// In time order.
    pub sections: Vec<Section>,
    pub tempo: TempoMap,
    /// Where the song ends, seconds.
    pub end: f64,
    /// The playhead.
    pub at: f64,
    /// How long it takes the engine to make a move, seconds: nearer than
    /// this, a bar line is missed.
    pub margin: f64,
    /// The stretch played round and round.
    pub round: Option<(f64, f64)>,
}

/// What a move waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Bar,
    Section,
    Song,
}

/// Where a move is made, and whether the place asked for was too near.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub at: f64,
    pub late: bool,
}

impl Here {
    /// The bar line after `at`.
    fn next_bar(&self, at: f64) -> f64 {
        self.bar_line(self.tempo.bar_at(Seconds(at + SAME)).bar + 1)
    }

    fn bar_line(&self, bar: i32) -> f64 {
        self.tempo
            .seconds_at_bar(BarPosition {
                bar,
                beat: 1,
                fraction: 0.0,
            })
            .0
    }

    /// `bars` bar lines before `at` (one it's on isn't counted), never
    /// before the song's beginning.
    pub fn bars_before(&self, at: f64, bars: u8) -> f64 {
        let bar = self.tempo.bar_at(Seconds(at - SAME)).bar;
        self.bar_line(bar - i32::from(bars) + 1).max(0.0)
    }

    /// The section `at` is in: of two that overlap, the one that started later.
    pub fn section_at(&self, at: f64) -> Option<usize> {
        self.sections
            .iter()
            .rposition(|section| section.start <= at + SAME && at + SAME < section.end)
    }

    /// The section that's played as soon as a move can be made.
    pub fn section(&self) -> Option<&Section> {
        self.sections.get(self.section_at(self.at + self.margin)?)
    }

    pub fn of_region(&self, region: u64) -> Option<&Section> {
        self.sections.iter().find(|section| section.region == region)
    }

    /// The section after the one playing (between two, the one to come).
    pub fn next(&self) -> Option<&Section> {
        let after = self.section_at(self.at).map_or(self.at, |now| self.sections[now].start);
        self.sections.iter().find(|section| section.start > after + SAME)
    }

    /// The section before the one playing.
    pub fn previous(&self) -> Option<&Section> {
        let before = self.section_at(self.at).map_or(self.at, |now| self.sections[now].start);
        self.sections.iter().rfind(|section| section.start + SAME < before)
    }

    /// Where `end` is come to next. Played round, nothing past the stretch
    /// is come to. Too near to make, it's a bar later.
    pub fn landing(&self, end: End) -> Landing {
        let place = match end {
            End::Bar => self.next_bar(self.at),
            End::Section => self
                .section_at(self.at)
                .map(|now| self.sections[now].end)
                .or_else(|| self.next().map(|next| next.start))
                .unwrap_or(self.end),
            End::Song => self.end,
        };
        let round = self.round.filter(|(_, end)| self.at < *end);
        let last = round.map_or(self.end, |(_, end)| end);
        let place = if self.at < last { place.min(last) } else { place };
        if place - self.at >= self.margin {
            return Landing { at: place, late: false };
        }
        let at = match round {
            // It has gone round by then: the bar line after its start.
            Some((start, end)) if place >= end - SAME => self.next_bar(start).min(end),
            // There's nothing after the song to be late into.
            _ if place >= self.end - SAME => place,
            _ => self.next_bar(place).min(last),
        };
        Landing { at, late: true }
    }

    /// Where the section after the next begins, coming from `lands`, to
    /// leave the next one out: `None` when the next is the last. `None`:
    /// there's none after `lands`.
    pub fn past_the_next(&self, lands: f64) -> Option<(Option<&Section>, f64)> {
        let next = self.sections.iter().position(|section| section.start >= lands - SAME)?;
        let after = self.sections.get(next + 1);
        Some((after, after.map_or(self.sections[next].end, |after| after.start)))
    }
}

/// Where the playhead is having passed from `at` on to `place`, `round` played
/// round and round.
pub fn round(place: f64, at: f64, round: Option<(f64, f64)>) -> f64 {
    match round {
        Some((start, end)) if at < end && place >= end && end - start > SAME => start + (place - end) % (end - start),
        _ => place,
    }
}

/// How long until the playhead at `at` comes to `place`, seconds: `None`
/// when it won't, as it's behind.
pub fn until(at: f64, round: Option<(f64, f64)>, place: f64) -> Option<f64> {
    let ahead = place - at;
    match round.filter(|(_, end)| at < *end) {
        // The end of the stretch is come to; what's past it isn't.
        Some((_, end)) if place > end + SAME => None,
        _ if ahead >= -SAME => Some(ahead.max(0.0)),
        Some((start, end)) if place >= start - SAME => Some(end - at + (place - start).max(0.0)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use tempo_map::TimeSignature;

    use super::*;

    /// 4/4 at 120: a bar is 2 s. Intro 4 s, verse 8 s, chorus 8 s, outro 4 s.
    fn here(at: f64) -> Here {
        let section = |region, name: &str, start, end| Section {
            region,
            name: name.into(),
            start,
            end,
        };
        Here {
            sections: vec![
                section(1, "Intro", 0.0, 4.0),
                section(2, "Verse", 4.0, 12.0),
                section(3, "Chorus", 12.0, 20.0),
                section(4, "Outro", 20.0, 24.0),
            ],
            tempo: TempoMap::constant(120.0, TimeSignature::COMMON),
            end: 24.0,
            at,
            margin: 0.03,
            round: None,
        }
    }

    fn lands(here: &Here, end: End) -> (f64, bool) {
        let landing = here.landing(end);
        ((landing.at * 1e6).round() / 1e6, landing.late)
    }

    #[test]
    fn a_move_lands_on_the_end_of_the_bar_the_section_or_the_song() {
        let now = here(5.0);
        assert_eq!(lands(&now, End::Bar), (6.0, false));
        assert_eq!(lands(&now, End::Section), (12.0, false));
        assert_eq!(lands(&now, End::Song), (24.0, false));
        assert_eq!(lands(&here(6.0), End::Bar), (8.0, false), "on a line: the next one");
    }

    #[test]
    fn a_move_asked_too_late_lands_one_bar_later_and_says_so() {
        assert_eq!(lands(&here(5.99), End::Bar), (8.0, true));
        assert_eq!(lands(&here(11.99), End::Section), (14.0, true));
        assert_eq!(lands(&here(23.99), End::Song), (24.0, true), "the song has no bar after it");
    }

    #[test]
    fn played_round_nothing_past_the_stretch_is_come_to() {
        let mut now = here(18.5);
        now.round = Some((12.0, 20.0));
        assert_eq!(lands(&now, End::Song), (20.0, false));
        now.at = 19.99;
        assert_eq!(lands(&now, End::Bar), (14.0, true), "a bar into the next time round");
        assert!((until(19.99, now.round, 14.0).unwrap() - 2.01).abs() < 1e-9);
        assert_eq!(until(19.99, now.round, 4.0), None, "the verse isn't come to again");
        assert_eq!(until(19.99, now.round, 22.0), None, "nor the outro");
        assert_eq!(until(5.0, None, 4.0), None);
        assert!(
            (round(29.0, 19.0, now.round) - 13.0).abs() < 1e-9,
            "a second round it, and one more"
        );
    }

    #[test]
    fn the_sections_beside_the_one_playing() {
        let name = |section: Option<&Section>| section.map(|section| section.name.clone());
        assert_eq!(name(here(5.0).next()).as_deref(), Some("Chorus"));
        assert_eq!(name(here(5.0).previous()).as_deref(), Some("Intro"));
        assert_eq!((name(here(0.0).previous()), name(here(21.0).next())), (None, None));
        assert_eq!(name(here(11.99).section()).as_deref(), Some("Chorus"), "the one a move is made in");
        assert_eq!(here(25.0).section(), None);
    }

    #[test]
    fn leaving_one_out_goes_to_the_one_after_it_or_the_end() {
        let to = |at: f64| here(at).past_the_next(here(at).landing(End::Section).at).map(|(_, to)| to);
        assert_eq!(to(5.0), Some(20.0), "the chorus left out");
        assert_eq!(to(13.0), Some(24.0), "the outro left out: the song's end");
        assert_eq!(to(21.0), None, "nothing after the last to leave out");
    }

    #[test]
    fn bars_are_counted_back_from_a_place_to_the_songs_beginning() {
        let now = here(5.0);
        assert_eq!(now.bars_before(12.0, 2), 8.0);
        assert_eq!(now.bars_before(5.0, 1), 4.0, "the bar it's in is one");
        assert_eq!(now.bars_before(2.0, 4), 0.0);
    }
}
