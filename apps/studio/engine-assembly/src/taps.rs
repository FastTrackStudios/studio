//! The engine's live taps ([`render::LiveTapping`]): a point of the mix
//! copied out of playback while the song plays. Opening one puts a tap node
//! (`live-tap`) in the graph where `project-graph` places it
//! ([`project_graph::place_taps`]), through an ordinary commit; closing it
//! takes it out the same way. Its ring is made when its node is (off the
//! audio thread); what it heard is read from its reader here, never
//! waiting on the audio thread.

use std::sync::{Arc, Mutex, PoisonError};

use project::{Project as _, ProjectRef};
use project_graph::{TapAt, TapPlace, TapStrip};
use render::{LiveTapping, Point, Tap, TapHeard};

use crate::Mix;

/// One open tap: how much it keeps, and its reader once its node is made.
pub(crate) struct Tapped {
    pub keep: usize,
    pub reader: Option<live_tap::TapReader>,
    /// Put in the graph aligned with its outputs (a render's stem, in time
    /// with the mix), not as soon as its place has it (a live listen).
    pub aligned: bool,
}

/// Where a point is tapped in the graph; none for a block inside Signal.
pub(crate) fn place_of(point: &Point) -> Option<TapPlace> {
    let at = match &point.at {
        Tap::Input => TapAt::Input,
        Tap::PreFx => TapAt::PreFx,
        Tap::FxIn { place } => TapAt::FxIn(*place),
        Tap::FxOut { place } => TapAt::FxOut(*place),
        Tap::PostFx => TapAt::PostFx,
        Tap::PostFader => TapAt::PostFader,
        Tap::BlockPre { .. } | Tap::BlockPost { .. } => return None,
    };
    Some(TapPlace {
        strip: TapStrip::Track(point.track),
        at,
    })
}

/// Whether `point` is in the song: its track is, and an effect's place it
/// names is one of the track's chain, counted as the chain is shown.
pub(crate) fn check(state: &project::ProjectState, point: &Point) -> Result<(), String> {
    let track = point.track;
    if state.tracks.get(track).is_none() {
        return Err(format!("there's no track {}", track.0));
    }
    let (Tap::FxIn { place } | Tap::FxOut { place }) = point.at else {
        return Ok(());
    };
    let owner = effect_chains::Owner::Track(track);
    let chain = state.effects.chain(owner);
    match chain.map_or(0, |of| project_graph::effects::places(of, owner).len()) {
        there if place as usize <= there => Ok(()),
        0 => Err(format!("track {} has no effects, so no place {place}", track.0)),
        there => Err(format!("track {} has no effect at place {place}: its last is at {there}", track.0)),
    }
}

/// The engine's live taps, over its mix.
pub struct EngineTaps {
    pub(crate) wake: Arc<crate::idle::Wake>,
    pub(crate) mix: Arc<Mutex<Mix>>,
    pub(crate) project: ProjectRef,
    pub(crate) rate: u32,
}

impl EngineTaps {
    fn reader(&self, place: &TapPlace) -> Option<live_tap::TapReader> {
        let mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.taps.get(place).and_then(|tapped| tapped.reader.clone())
    }
}

impl EngineTaps {
    /// Tap each of `points` for a render, keeping its last `keep` frames:
    /// aligned with the mix's outputs, so frame k of each is frame k of the
    /// master. Put in the graph together, in one change.
    ///
    /// # Errors
    ///
    /// A block inside Signal, which no tap reaches; a track or an effect's
    /// place there isn't.
    pub(crate) fn open_aligned(&self, points: &[Point], keep: usize) -> Result<(), String> {
        let state = self.project.state();
        let mut places = Vec::with_capacity(points.len());
        for point in points {
            places.push(place_of(point).ok_or("a block inside Signal can't be tapped")?);
            check(&state, point)?;
        }
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        for place in places {
            mix.taps.insert(
                place,
                Tapped {
                    keep,
                    reader: None,
                    aligned: true,
                },
            );
        }
        self.wake.tapped.store(true, std::sync::atomic::Ordering::Release);
        mix.follow(&state);
        Ok(())
    }

    /// The last `frames` frames `point`'s tap heard, interleaved stereo.
    pub(crate) fn last(&self, point: &Point, frames: usize) -> Option<Vec<f32>> {
        Some(self.reader(&place_of(point)?)?.last(frames))
    }
}

impl LiveTapping for EngineTaps {
    fn open(&self, point: &Point, keep_s: f64) -> Result<(), String> {
        let place = place_of(point).ok_or("a block inside Signal can't be tapped live")?;
        let state = self.project.state();
        check(&state, point)?;
        let keep = (keep_s.max(0.0) * f64::from(self.rate)).ceil() as usize;
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        mix.taps.entry(place).or_insert(Tapped {
            keep,
            reader: None,
            aligned: false,
        });
        self.wake.tapped.store(true, std::sync::atomic::Ordering::Release);
        mix.follow(&state);
        Ok(())
    }

    fn close(&self, point: &Point) {
        let Some(place) = place_of(point) else { return };
        let state = self.project.state();
        let mut mix = self.mix.lock().unwrap_or_else(PoisonError::into_inner);
        if mix.taps.remove(&place).is_some() {
            mix.follow(&state);
            self.wake.tapped.store(!mix.taps.is_empty(), std::sync::atomic::Ordering::Release);
        }
    }

    fn heard(&self, point: &Point, seconds: f64) -> Option<TapHeard> {
        let reader = self.reader(&place_of(point)?)?;
        let rate = f64::from(self.rate);
        let counts = reader.counts();
        Some(TapHeard {
            heard_s: counts.heard as f64 / rate,
            receiving: counts.heard > 0 && (counts.since_sound as f64) < rate / 2.0,
            dropped_blocks: counts.dropped_blocks,
            samples: reader.last((seconds.max(0.0) * rate).round() as usize),
            rate: self.rate,
        })
    }
}
