//! Home's transport and meters as they're heard here.
//!
//! Home says what its transport does as it does it, and what its meters read
//! as they read it. The sound comes later, by the line and the buffer: a
//! window that showed either at once would be ahead of the ears. The frames
//! that are played say which of home's they are ([`Moment`]), so [`Far`]
//! shows the playhead of the frame being heard and the levels of that one.
//!
//! What was asked for and isn't heard yet is in [`Far::sent`], as with an
//! engine here: a button pressed twice does two things.

use std::collections::{BTreeMap, VecDeque};

use mixer::Levels;
use sound_stream::Moment;
use time::{SampleRate, Samples};
use track::TrackId;
use transport::{TransportAction, TransportState};

use crate::{
    desk::{Listening, News, Say},
    strips::{StripPoint, StripReading},
};

/// Levels waiting to be heard: over a minute of them.
const MOST_WAITING: usize = 2_048;

struct Told {
    clock: u64,
    done: u32,
    state: TransportState,
}

struct Reading {
    clock: u64,
    master: Levels,
    tracks: Vec<(TrackId, Levels)>,
    gone: Vec<TrackId>,
}

/// Every meter, as heard.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Meters {
    pub master: Levels,
    pub tracks: BTreeMap<TrackId, Levels>,
}

/// An engine at home, from here.
#[derive(Default)]
pub struct Far {
    told: Option<Told>,
    /// Asked for, and not known to be done.
    moves: VecDeque<(u32, TransportAction)>,
    moved: u32,
    waiting: VecDeque<Reading>,
    meters: Meters,
    strip: Option<Strip>,
    listening: Option<Listening>,
}

/// The channel whose meter card is open here.
struct Strip {
    point: StripPoint,
    /// How many readings came, and the last.
    readings: u64,
    last: Option<StripReading>,
}

/// Nothing new has been played for this long, in parts of a second: it's
/// silent, and the playhead stands where it was last heard.
const STANDS: u64 = 4;

impl Far {
    /// Ask home for `action`: what to say to it.
    pub fn asks(&mut self, action: TransportAction) -> Say {
        self.moved = self.moved.wrapping_add(1).max(1);
        self.moves.push_back((self.moved, action));
        Say::Move {
            number: self.moved,
            action,
        }
    }

    /// The line is new: what was asked on the last one may be done or not,
    /// and home will say how things stand.
    pub fn starts_again(&mut self) {
        self.moves.clear();
        self.told = None;
    }

    /// Whether somebody listens at home, so that nothing disturbs the sound;
    /// none until home says, and from one that's too old to. What it said
    /// last while the line is down: that line's end ends no listening.
    #[must_use]
    pub fn listening(&self) -> Option<Listening> {
        self.listening
    }

    pub fn hear(&mut self, news: News) {
        match news {
            News::Transport { clock, done, state } => {
                self.told = Some(Told { clock, done, state });
                self.moves.retain(|(number, _)| *number > done);
            }
            News::Refused { number, .. } => self.moves.retain(|(asked, _)| *asked != number),
            News::Levels {
                clock,
                master,
                tracks,
                gone,
            } => {
                if self.waiting.len() == MOST_WAITING
                    && let Some(reading) = self.waiting.pop_front()
                {
                    self.meters.read(reading);
                }
                self.waiting.push_back(Reading {
                    clock,
                    master,
                    tracks,
                    gone,
                });
            }
            News::Strip { point, reading } => {
                // One of a point that isn't looked at any more was on its way.
                if let Some(strip) = self.strip.as_mut().filter(|strip| strip.point == point) {
                    strip.readings += 1;
                    strip.last = Some(reading);
                }
            }
            News::Listening(listening) => self.listening = Some(listening),
            News::Kit { .. } | News::Open(_) | News::Review { .. } => {}
        }
    }

    /// The meter card here shows `point` from now on: what to say to home.
    /// Saying it again keeps what was read.
    pub fn watches_strip(&mut self, point: StripPoint) -> Say {
        if self.strip.as_ref().is_none_or(|strip| strip.point != point) {
            self.strip = Some(Strip {
                point,
                readings: 0,
                last: None,
            });
        }
        Say::Strip { point: Some(point) }
    }

    /// The card of `point` closed: what to say, unless another took its place.
    pub fn leaves_strip(&mut self, point: StripPoint) -> Option<Say> {
        self.strip.take_if(|strip| strip.point == point)?;
        Some(Say::Strip { point: None })
    }

    #[must_use]
    pub fn strip_watched(&self) -> Option<StripPoint> {
        self.strip.as_ref().map(|strip| strip.point)
    }

    /// How many readings of the watched point came, and the last. It isn't
    /// held back till its sound is heard: it's of the last seconds, and there
    /// may be no sound here at all.
    #[must_use]
    pub fn strip(&self) -> (u64, Option<&StripReading>) {
        self.strip.as_ref().map_or((0, None), |strip| (strip.readings, strip.last.as_ref()))
    }

    /// This device's clock, at `now` of its `rate`, counted at home's: a
    /// [`Moment`]'s `here` is.
    #[must_use]
    pub fn clock(&self, now: u64, rate: SampleRate) -> u64 {
        let homes = self.told.as_ref().map_or(rate, |told| told.state.rate);
        if homes == rate {
            return now;
        }
        (now as f64 * f64::from(homes.hz()) / f64::from(rate.hz())) as u64
    }

    /// The transport as it's heard, by this device's [`clock`](Self::clock),
    /// which reads `now`.
    #[must_use]
    pub fn state(&self, moment: Option<Moment>, now: u64, rate: SampleRate) -> TransportState {
        let told = self.told.as_ref().map_or(TransportState::new(rate, 120.0), |told| told.state);
        let Some(moment) = moment else {
            return TransportState {
                playing: false,
                anchor: told.anchor,
                anchor_clock: now,
                locating: None,
                ..told
            };
        };
        let sounding = now < moment.here.saturating_add(u64::from(rate.hz()) / STANDS);
        let playing = sounding && moment.rate != 0.0;
        TransportState {
            playing,
            anchor: Samples(moment.position.floor() as i64),
            anchor_fraction: moment.position - moment.position.floor(),
            anchor_clock: moment.here,
            play_rate: if playing { moment.rate } else { told.play_rate },
            locating: None,
            ..told
        }
    }

    /// The transport once all that was asked for is done, by this device's
    /// [`clock`](Self::clock). Its place is home's as it will be heard.
    #[must_use]
    pub fn sent(&self, moment: Option<Moment>, now: u64, rate: SampleRate) -> TransportState {
        let base = match (&self.told, moment) {
            (Some(told), Some(moment)) => {
                let here = |clock: u64| (moment.here + clock).saturating_sub(moment.clock);
                TransportState {
                    anchor_clock: here(told.state.anchor_clock),
                    locating: told.state.locating.map(|locate| transport::Locate {
                        at: here(locate.at),
                        ..locate
                    }),
                    ..told.state
                }
            }
            (Some(told), None) => TransportState {
                anchor: told.state.position_at(told.clock),
                anchor_clock: now,
                locating: None,
                ..told.state
            },
            (None, _) => self.state(moment, now, rate),
        };
        let done = self.told.as_ref().map_or(0, |told| told.done);
        self.moves
            .iter()
            .filter(|(number, _)| *number > done)
            .fold(base, |state, (_, action)| state.apply(*action, now).unwrap_or(state))
    }

    /// The meters of home's frame `clock`, which is heard now; none before
    /// the first is.
    pub fn meters(&mut self, clock: Option<u64>) -> &Meters {
        match clock {
            Some(clock) => {
                while let Some(reading) = self.waiting.pop_front_if(|reading| reading.clock <= clock) {
                    self.meters.read(reading);
                }
            }
            None => self.meters = Meters::default(),
        }
        &self.meters
    }
}

impl Meters {
    fn read(&mut self, reading: Reading) {
        self.master = reading.master;
        self.tracks.extend(reading.tracks);
        for track in reading.gone {
            self.tracks.remove(&track);
        }
    }
}
