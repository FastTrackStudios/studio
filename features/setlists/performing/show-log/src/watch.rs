//! What the engine is doing, looked at every few milliseconds, as the log's
//! lines: only what changed since the last look.

use alloc::collections::BTreeMap;
use alloc::string::String;
use alloc::vec::Vec;

use crate::{Bar, Cause, Kind, Tempo};

/// A playhead this far from where it was going was put there, seconds.
const PUT: f64 = 0.02;

/// A section of the song heard.
#[derive(Debug, Clone, PartialEq)]
pub struct Section {
    pub start: f64,
    pub end: f64,
    pub name: String,
}

/// One look at the engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Seen<'a> {
    /// The engine's clock, and its frames a second.
    pub frame: u64,
    pub rate: u32,
    /// The set entry heard, and its song's title.
    pub song: (u64, &'a str),
    /// Where its playhead is, seconds, and how fast it goes (0: it stands).
    pub at: f64,
    pub speed: f64,
    /// The bar of the song it's in, and its tempo.
    pub bar: u32,
    pub tempo: Tempo,
    /// The sound card is gone.
    pub lost: bool,
    /// Gaps heard since the engine began.
    pub gaps: u64,
}

/// The playhead's line: where it was at a frame, and how fast it went.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Going {
    frame: u64,
    at: f64,
    speed: f64,
}

/// What was seen last.
#[derive(Debug, Clone, Default)]
pub struct Watch {
    song: Option<u64>,
    going: Option<Going>,
    /// Where it was at the last look.
    last: f64,
    section: Option<Section>,
    /// How often each section began in this song, by its start's bits.
    passes: BTreeMap<u64, u32>,
    bar: Option<u32>,
    tempo: Option<Tempo>,
    lost: bool,
    gaps: Option<u64>,
}

/// The cause of a gap in a stretch that went as `bar` says.
pub fn cause(lost: bool, bar: &Bar) -> Cause {
    match bar {
        _ if lost => Cause::DeviceLost,
        Bar { reads: 1.., .. } => Cause::DiskLate,
        Bar {
            waited: 1.., over: 1.., ..
        } => Cause::WorkerWaited,
        Bar { over: 1.., .. } => Cause::LateBlock,
        Bar { late: 1.., .. } => Cause::LateWake,
        _ => Cause::Unknown,
    }
}

impl Watch {
    /// What's new in `seen`. `sections` are the song's, asked for when it
    /// may be in another; `health` is how the computer was since it was
    /// last asked for: once a bar, and when there was a gap.
    pub fn look(&mut self, seen: &Seen<'_>, sections: impl FnOnce() -> Vec<Section>, health: impl FnOnce() -> Option<Bar>) -> Vec<Kind> {
        let mut new = Vec::new();
        let (entry, title) = seen.song;
        if self.song != Some(entry) {
            *self = Watch {
                song: Some(entry),
                lost: self.lost,
                gaps: self.gaps,
                ..Watch::default()
            };
            new.push(Kind::Song {
                entry,
                title: title.into(),
            });
        }
        let put = self.going.is_none_or(|going| {
            let since = seen.frame.saturating_sub(going.frame) as f64 / f64::from(seen.rate.max(1));
            going.speed != seen.speed || (going.at + since * going.speed - seen.at).abs() > PUT
        });
        if put {
            self.going = Some(Going {
                frame: seen.frame,
                at: seen.at,
                speed: seen.speed,
            });
            new.push(Kind::Place {
                seconds: seen.at,
                speed: seen.speed,
            });
        }
        let new_bar = seen.speed != 0.0 && self.bar != Some(seen.bar);
        // Straight on in the same tempo, the bars follow from the last said.
        let same = |said: Tempo| Tempo { bar: 0.0, ..said } == Tempo { bar: 0.0, ..seen.tempo };
        if seen.speed != 0.0 && (put || new_bar && !self.tempo.is_some_and(same)) {
            self.tempo = Some(seen.tempo);
            new.push(Kind::Tempo(seen.tempo));
        }
        // Round again counts as begun again: it went back within it.
        let back = put && seen.at < self.last - PUT;
        let outside = self
            .section
            .as_ref()
            .is_none_or(|section| !(section.start..section.end).contains(&seen.at));
        if seen.speed != 0.0 && (outside || back) {
            let entered = sections()
                .into_iter()
                .find(|section| (section.start..section.end).contains(&seen.at));
            if let Some(section) = &entered {
                let pass = self.passes.entry(section.start.to_bits()).or_default();
                *pass += 1;
                new.push(Kind::Section {
                    name: section.name.clone(),
                    pass: *pass,
                });
            }
            self.section = entered;
        }
        self.last = seen.at;
        if self.lost != seen.lost {
            self.lost = seen.lost;
            new.push(Kind::Device { lost: seen.lost });
        }
        let gaps = seen.gaps.saturating_sub(self.gaps.unwrap_or(seen.gaps));
        self.gaps = Some(seen.gaps);
        if new_bar || gaps > 0 {
            self.bar = Some(seen.bar);
            let health = health();
            if gaps > 0 {
                new.push(Kind::Gap {
                    count: gaps,
                    cause: cause(seen.lost, &health.unwrap_or_default()),
                });
            }
            new.extend(health.map(Kind::Bar));
        }
        new
    }
}
