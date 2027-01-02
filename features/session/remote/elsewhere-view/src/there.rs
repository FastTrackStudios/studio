//! That computer, and the line to it, in words.

use home_machine::desk::{Listening, Offered};
use serde::Serialize;

/// The other computer, looked at or being sat at.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct There {
    pub key: String,
    pub name: String,
    pub line: Line,
    /// The song it has open.
    pub open: Option<String>,
    /// And its number among the `projects`.
    pub open_id: Option<u64>,
    pub opening: Option<String>,
    /// The song this window is at, its number and its name, which that
    /// computer has open no more: its Session was started again, or another
    /// was opened there and closed.
    pub closed: Option<(u64, String)>,
    pub projects: Vec<Offered>,
    /// Whether this window is at that song.
    pub inside: bool,
    pub closely: bool,
    pub sounds: bool,
    /// This browser lets no sound out before a press on the page.
    pub waits_for_a_tap: bool,
    pub direct: Option<bool>,
    pub delay_ms: Option<u64>,
    pub round_trip_ms: Option<u64>,
    /// Times the sound broke off.
    pub breaks: u64,
    /// Nothing can be heard: its frames a second, and this computer's.
    pub rates_differ: Option<(u32, u32)>,
    /// It's converted, from its frames a second to this device's.
    pub converted: Option<(u32, u32)>,
    /// Steps made here that wait for the line.
    pub waiting: u32,
    /// Somebody listens there; none until it says, and from one that's too
    /// old to.
    pub listening: Option<Listening>,
}

impl There {
    /// Whether all is well: its sound comes.
    #[must_use]
    pub fn is_heard(&self) -> bool {
        self.line == Line::Up && self.sounds && self.opening.is_none() && self.closed.is_none() && !self.waits_for_a_tap
    }

    /// Whether a press on the page is all that's missing to hear it.
    #[must_use]
    pub fn asks_for_a_tap(&self) -> bool {
        self.waits_for_a_tap
            && self.inside
            && self.line == Line::Up
            && self.opening.is_none()
            && self.closed.is_none()
            && self.rates_differ.is_none()
    }

    /// Whether what's done here gets there no more: the line dropped, or that
    /// computer closed the song. Its sound says nothing about that: a busy
    /// one makes none for seconds and takes every press meanwhile.
    #[must_use]
    pub fn is_cut_off(&self) -> bool {
        self.inside && (self.line != Line::Up || self.closed.is_some())
    }

    /// Whether its sound came, and doesn't just now, over a line that's up.
    #[must_use]
    pub fn is_late(&self) -> bool {
        self.line == Line::Up && self.inside && !self.sounds && self.delay_ms.is_some() && self.rates_differ.is_none()
    }

    /// Whether [`line`] is worth a row of the song's page. A gap in the sound
    /// isn't, nor a tap that's missing: the page's sign says it, and a row
    /// that comes for a second moves what a thumb was about to press.
    #[must_use]
    pub fn wants_a_row(&self) -> bool {
        !self.is_heard() && !self.is_late() && !self.asks_for_a_tap()
    }

    /// The song to ask that computer to open again: it closed it, and
    /// listens.
    #[must_use]
    pub fn to_open_again(&self) -> Option<&(u64, String)> {
        self.closed.as_ref().filter(|_| self.line == Line::Up)
    }

    /// The line in a word, where there's no room for [`line`].
    #[must_use]
    pub fn mark(&self) -> String {
        match self.delay_ms {
            _ if self.to_open_again().is_some() => "Closed".into(),
            _ if self.is_cut_off() => "Lost".into(),
            _ if self.asks_for_a_tap() => "Tap to hear".into(),
            _ if self.is_late() => "No sound".into(),
            Some(ms) if self.sounds => format!("{ms} ms"),
            _ => self.name.clone(),
        }
    }

    /// A computer being called, before anything's known of it.
    #[must_use]
    pub fn called(key: String, name: String) -> There {
        There {
            key,
            name,
            line: Line::Connecting,
            open: None,
            open_id: None,
            opening: None,
            closed: None,
            projects: Vec::new(),
            inside: false,
            closely: false,
            sounds: false,
            waits_for_a_tap: false,
            direct: None,
            delay_ms: None,
            round_trip_ms: None,
            breaks: 0,
            rates_differ: None,
            converted: None,
            waiting: 0,
            listening: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Line {
    Connecting,
    Up,
    /// It was up: it's tried until it is again.
    Dropped,
    NotLetIn,
}

/// The line in a few words.
#[must_use]
pub fn line(there: &There) -> String {
    match there.line {
        Line::Connecting => "Connecting…".into(),
        // It goes for a moment as that computer hands the song over.
        Line::Dropped => match &there.opening {
            Some(name) => format!("Opening {name}…"),
            None if there.waiting == 0 => "Connection lost · Joining again…".into(),
            None if there.waiting == 1 => "1 change waits · Joining again…".into(),
            None => format!("{} changes wait · Joining again…", there.waiting),
        },
        Line::NotLetIn => "Not let in there".into(),
        Line::Up if there.closed.is_some() => match (&there.opening, &there.closed) {
            (Some(name), _) => format!("Opening {name}…"),
            (None, song) => format!("{} was closed there", song.as_ref().map_or("The song", |(_, name)| name)),
        },
        Line::Up if !there.inside => match &there.opening {
            Some(name) => format!("Opening {name}…"),
            None => "Connected".into(),
        },
        Line::Up => {
            if let Some((theirs, ours)) = there.rates_differ {
                return format!("No sound: {theirs} Hz there, {ours} Hz here");
            }
            match (&there.open, &there.opening) {
                (_, Some(name)) => return format!("Opening {name}…"),
                (None, None) => return "No song open there".into(),
                (Some(_), None) => {}
            }
            if there.asks_for_a_tap() {
                return "Tap to hear it".into();
            }
            if !there.sounds {
                return "Waiting for sound…".into();
            }
            let way = there.direct.map(|direct| if direct { "Direct" } else { "Relay" }.to_owned());
            let delay = there.delay_ms.map(|ms| format!("{ms} ms"));
            let converted = there
                .converted
                .map(|(theirs, ours)| format!("{} → {} kHz", f64::from(theirs) / 1e3, f64::from(ours) / 1e3));
            let said: Vec<String> = delay.into_iter().chain(way).chain(converted).collect();
            if said.is_empty() { "Connected".into() } else { said.join(" · ") }
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn there() -> There {
        There {
            key: "k".into(),
            name: "Studio".into(),
            line: Line::Up,
            open: Some("A song".into()),
            open_id: None,
            opening: None,
            closed: None,
            projects: Vec::new(),
            inside: true,
            closely: false,
            sounds: true,
            waits_for_a_tap: false,
            direct: Some(true),
            delay_ms: Some(62),
            round_trip_ms: Some(12),
            breaks: 0,
            rates_differ: None,
            converted: None,
            waiting: 0,
            listening: None,
        }
    }

    #[test]
    fn the_line_is_said_in_a_few_words() {
        assert_eq!(line(&there()), "62 ms · Direct");
        let relay = There {
            direct: Some(false),
            ..there()
        };
        assert_eq!(line(&relay), "62 ms · Relay");
        let between = There { direct: None, ..there() };
        assert_eq!(line(&between), "62 ms");
        let converted = There {
            converted: Some((44_100, 48_000)),
            ..there()
        };
        assert_eq!(line(&converted), "62 ms · Direct · 44.1 → 48 kHz");
        let none = There { open: None, ..there() };
        assert_eq!(line(&none), "No song open there");
        let looked_at = There { inside: false, ..there() };
        assert_eq!(line(&looked_at), "Connected");
        let opening = There {
            opening: Some("Another".into()),
            ..looked_at
        };
        assert_eq!(line(&opening), "Opening Another…");
        let handed_over = There {
            line: Line::Dropped,
            ..opening
        };
        assert_eq!(line(&handed_over), "Opening Another…");
        let silent = There {
            sounds: false,
            delay_ms: None,
            ..there()
        };
        assert_eq!(line(&silent), "Waiting for sound…");
        assert!(!silent.is_cut_off() && !silent.is_late(), "it hasn't come yet");
        let late = There { sounds: false, ..there() };
        assert_eq!((line(&late).as_str(), late.mark().as_str()), ("Waiting for sound…", "No sound"));
        assert!(!late.is_cut_off() && !late.is_heard(), "every press gets there");
        assert!(!late.wants_a_row() && silent.wants_a_row(), "the page stays where it is in a gap");
        let hushed = There {
            waits_for_a_tap: true,
            ..there()
        };
        assert_eq!((line(&hushed).as_str(), hushed.mark().as_str()), ("Tap to hear it", "Tap to hear"));
        assert!(!hushed.is_heard() && !hushed.is_cut_off() && !hushed.wants_a_row());
        let hushed_and_gone = There {
            line: Line::Dropped,
            ..hushed
        };
        assert!(!hushed_and_gone.asks_for_a_tap() && hushed_and_gone.wants_a_row(), "a tap won't do");
        let late_and_gone = There {
            line: Line::Dropped,
            ..late
        };
        assert_eq!((late_and_gone.is_cut_off(), late_and_gone.mark().as_str()), (true, "Lost"));
        assert!(late_and_gone.wants_a_row());
        assert_eq!((there().is_cut_off(), there().mark().as_str()), (false, "62 ms"));
        let closed = There {
            open: None,
            closed: Some((3, "A song".into())),
            ..there()
        };
        assert_eq!(
            (line(&closed).as_str(), closed.mark().as_str()),
            ("A song was closed there", "Closed")
        );
        assert!(closed.is_cut_off() && !closed.is_heard(), "nothing done here gets into it");
        let again = There {
            opening: Some("A song".into()),
            ..closed.clone()
        };
        assert_eq!(line(&again), "Opening A song…");
        let gone = There {
            line: Line::Dropped,
            ..closed
        };
        assert_eq!(
            (line(&gone).as_str(), gone.mark().as_str()),
            ("Connection lost · Joining again…", "Lost")
        );
        assert_eq!(gone.to_open_again(), None, "nobody to ask");
        let dropped = There {
            line: Line::Dropped,
            ..there()
        };
        assert_eq!(line(&dropped), "Connection lost · Joining again…");
        for (waiting, says) in [(1, "1 change waits · Joining again…"), (12, "12 changes wait · Joining again…")] {
            assert_eq!(
                line(&There {
                    waiting,
                    ..dropped.clone()
                }),
                says
            );
        }
        let rates = There {
            rates_differ: Some((48_000, 44_100)),
            ..there()
        };
        assert_eq!(line(&rates), "No sound: 48000 Hz there, 44100 Hz here");
    }
}
