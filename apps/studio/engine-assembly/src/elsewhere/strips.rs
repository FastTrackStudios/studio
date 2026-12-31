//! One channel measured, for the meter card beside it: here, or by the
//! machine the song is on.

use std::sync::{Arc, Weak};

use effect_chains::Owner;
use home_machine::strips::{StripFigures, StripLine, StripPoint, StripReading, StripTap};
use project::Project as _;
use render::{Listening as _, Point, ReadTaps, Tap};
use track::TrackId;

use super::Elsewhere;
use crate::Engine;

/// A loudness of the last three seconds, as a short-term meter has.
const SECONDS: f64 = 3.0;
/// So many reads without a word from home, and it's asked again.
const ASKS_AGAIN: u32 = 12;

impl Engine {
    /// Measure `point` for as long as what's returned is kept: of the song
    /// here, or at home when it's elsewhere. Reading it and dropping it may
    /// wait, so it belongs on a thread of its own.
    #[must_use]
    pub fn strip_line(self: &Arc<Self>, point: StripPoint) -> Box<dyn StripLine> {
        let engine = Arc::downgrade(self);
        if self.is_elsewhere() {
            self.elsewhere.watch_strip(point);
            Box::new(There {
                engine,
                point,
                heard: 0,
                unheard: 0,
            })
        } else {
            Box::new(Here { engine, point, own: false })
        }
    }

    /// The most any compressor of `track` takes off now, dB. One that's
    /// silent says 0; none when no effect of its says at all.
    #[must_use]
    pub fn strip_reduction(&self, track: TrackId) -> Option<f32> {
        let project = self.project.state();
        let chain = project.effects.chain(Owner::Track(track))?;
        chain
            .lanes
            .iter()
            .flat_map(|lane| &lane.blocks)
            .filter(|block| !block.bypass && !block.unloaded)
            .filter(|block| matches!(block.kind.processor().to_string().as_str(), "fts:comp" | "fts:de-esser"))
            .filter_map(|block| Some(self.compressor_meters(block.id.parse().ok()?).ok()??.gr_db))
            .filter(|db| db.is_finite())
            .reduce(f32::max)
    }
}

struct Here {
    engine: Weak<Engine>,
    point: StripPoint,
    /// This one opened the tap, so this one closes it: another card, or an
    /// agent, may look at the same point.
    own: bool,
}

impl Here {
    fn tap(&self) -> Point {
        let at = match self.point.tap {
            StripTap::Input => Tap::Input,
            StripTap::PreFader => Tap::PostFx,
            StripTap::PostFader => Tap::PostFader,
        };
        Point {
            track: self.point.track,
            at,
        }
    }

    fn figures(&mut self, engine: &Engine) -> Result<Option<StripFigures>, String> {
        let read = engine.listening.read_live_taps(ReadTaps {
            point: Some(self.tap()),
            seconds: Some(SECONDS),
        });
        if let Some(reading) = read.into_iter().next() {
            return Ok(reading.figures.map(|figures| StripFigures {
                integrated_lufs: figures.loudness.integrated_lufs,
                true_peak_dbtp: figures.loudness.true_peak_dbtp,
                rms_dbfs: figures.rms_dbfs,
                crest_db: figures.crest_db,
            }));
        }
        // The first read, or whoever opened it has just closed it.
        engine
            .listening
            .open_live_tap(self.tap(), Some(SECONDS))
            .map_err(|why| why.to_string())?;
        self.own = true;
        Ok(None)
    }
}

impl StripLine for Here {
    fn read(&mut self) -> StripReading {
        let Some(engine) = self.engine.upgrade() else {
            return StripReading::refused("The song is closed.");
        };
        StripReading {
            figures: self.figures(&engine),
            reduction_db: engine.strip_reduction(self.point.track),
        }
    }
}

impl Drop for Here {
    fn drop(&mut self) {
        if self.own
            && let Some(engine) = self.engine.upgrade()
        {
            engine.listening.close_live_tap(self.tap());
        }
    }
}

struct There {
    engine: Weak<Engine>,
    point: StripPoint,
    /// Readings that came until the last read, and reads since the last came.
    heard: u64,
    unheard: u32,
}

impl StripLine for There {
    fn read(&mut self) -> StripReading {
        let Some(engine) = self.engine.upgrade() else {
            return StripReading::refused("The song is closed.");
        };
        let Some((watched, came, last)) = engine.elsewhere.strip() else {
            return StripReading::refused("The song is closed.");
        };
        if watched.is_some_and(|point| point != self.point) {
            return StripReading::refused("Another meter is open.");
        }
        if came != self.heard {
            (self.heard, self.unheard) = (came, 0);
        }
        self.unheard += 1;
        // The line may be a new one, or another card took the place and went.
        if (watched.is_none() || self.unheard.is_multiple_of(ASKS_AGAIN)) && !engine.elsewhere.watch_strip(self.point) {
            return StripReading::refused("The computer playing the song can't be reached.");
        }
        if self.unheard > ASKS_AGAIN {
            return StripReading::refused("No answer. Is Session up to date on the computer playing the song?");
        }
        last.unwrap_or(StripReading {
            figures: Ok(None),
            reduction_db: None,
        })
    }
}

impl Drop for There {
    fn drop(&mut self) {
        if let Some(engine) = self.engine.upgrade() {
            engine.elsewhere.leave_strip(self.point);
        }
    }
}

impl Elsewhere {
    /// Whether home was told.
    fn watch_strip(&self, point: StripPoint) -> bool {
        self.with(|now| {
            let say = now.far.watches_strip(point);
            now.away.say(say)
        })
        .unwrap_or(false)
    }

    fn leave_strip(&self, point: StripPoint) {
        self.with(|now| {
            if let Some(say) = now.far.leaves_strip(point) {
                // Not reached: home lets go of it by itself.
                now.away.say(say);
            }
        });
    }

    /// The point watched, how many readings of it came, and the last.
    fn strip(&self) -> Option<(Option<StripPoint>, u64, Option<StripReading>)> {
        self.with(|now| {
            let (came, last) = now.far.strip();
            (now.far.strip_watched(), came, last.cloned())
        })
    }
}
