//! Snapshots placed in the song: where each is gone to, and the curve one
//! control plays because of it.
//!
//! The curve is made from the control's own value and the snapshots every
//! time it is asked for, and is played as an envelope is, so playback and a
//! render hear it on the same sample and nothing is written on the song.

use alloc::{sync::Arc, vec::Vec};

use curve::{Point, value_at};
use mixer::StripId;
use routing::SendId;

use crate::{Category, MixSnapshots, Placed, Snapshot, SnapshotError, SnapshotId, StripMix};

/// Two places this near are one.
const NEAR: f64 = 1e-3;

/// The shortest way there: at once would click.
const SHORTEST: f64 = 0.005;

/// What a placed snapshot moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Volume(StripId),
    Pan(StripId),
    Width(StripId),
    SendVolume(SendId),
    SendPan(SendId),
}

impl Snapshot {
    /// What it keeps `control` at, if it keeps it.
    #[must_use]
    pub fn keeps(&self, control: Control) -> Option<f64> {
        let strip = |id: StripId, category: Category, read: fn(&StripMix) -> f64| {
            let strip = match id {
                StripId::Track(track) => self.strips.get(&track),
                StripId::Master(_) => self.master.as_ref(),
            };
            strip.filter(|_| self.only.contains(&category)).map(read)
        };
        let send = |id: SendId| {
            let sends = self.sends.iter().filter(|_| self.only.contains(&Category::Sends));
            sends.into_iter().find(|send| send.id == id)
        };
        match control {
            Control::Volume(id) => strip(id, Category::Volume, |strip| strip.gain),
            Control::Pan(id) => strip(id, Category::Pan, |strip| strip.pan),
            Control::Width(id) => strip(id, Category::Width, |strip| strip.width),
            Control::SendVolume(id) => send(id).map(|send| send.gain),
            Control::SendPan(id) => send(id).map(|send| send.pan),
        }
    }
}

impl Control {
    /// Which part of a mix it is.
    #[must_use]
    pub fn category(self) -> Category {
        match self {
            Control::Volume(_) => Category::Volume,
            Control::Pan(_) => Category::Pan,
            Control::Width(_) => Category::Width,
            Control::SendVolume(_) | Control::SendPan(_) => Category::Sends,
        }
    }
}

impl MixSnapshots {
    /// Every place in the song a snapshot is gone to, in time order.
    #[must_use]
    pub fn placed(&self) -> Vec<(Placed, SnapshotId)> {
        let mut placed: Vec<(Placed, SnapshotId)> = self
            .all()
            .flat_map(|(id, snapshot)| snapshot.placed.iter().map(move |placed| (*placed, id)))
            .collect();
        placed.sort_by(|a, b| a.0.at.total_cmp(&b.0.at).then(a.1.cmp(&b.1)));
        placed
    }

    /// What `control`, set to `own`, plays through the placed snapshots;
    /// none when they leave it alone.
    #[must_use]
    pub fn placed_curve(&self, control: Control, own: f64) -> Option<Vec<Point>> {
        let mut points: Vec<Point> = Vec::new();
        for (Placed { at, glide }, id) in self.placed() {
            let Some(value) = self.get(id).and_then(|snapshot| snapshot.keeps(control)) else {
                continue;
            };
            // From where it is by then: on its way to the one before, maybe.
            let from = value_at(&points, at).unwrap_or(own);
            points.retain(|point| point.at < at);
            points.push(Point::new(at, from));
            points.push(Point::new(at + glide.max(SHORTEST), value));
        }
        (!points.is_empty()).then_some(points)
    }

    /// Every place where its time is now (the song's tempo changed).
    pub fn keep_placed(&mut self, now: impl Fn(f64) -> f64) {
        if self.all().all(|(_, snapshot)| snapshot.placed.is_empty()) {
            return;
        }
        for snapshot in Arc::make_mut(&mut self.snapshots).values_mut() {
            if !snapshot.placed.is_empty() {
                for placed in &mut Arc::make_mut(snapshot).placed {
                    placed.at = now(placed.at);
                }
            }
        }
    }

    pub(crate) fn place(&mut self, id: SnapshotId, placed: Placed) -> Result<(), SnapshotError> {
        let Placed { at, glide } = placed;
        let is_time = |seconds: f64| seconds.is_finite() && seconds >= 0.0;
        if !is_time(at) || !is_time(glide) {
            return Err(SnapshotError::BadPlace { at, glide });
        }
        if self.at_place(at).is_some() {
            return Err(SnapshotError::PlaceTaken { at });
        }
        let snapshots = Arc::make_mut(&mut self.snapshots);
        let snapshot = Arc::make_mut(snapshots.get_mut(&id).ok_or(SnapshotError::NoSuchSnapshot { id })?);
        let n = snapshot.placed.partition_point(|other| other.at < at);
        snapshot.placed.insert(n, placed);
        Ok(())
    }

    /// The place at `at` taken away, and what was there.
    pub(crate) fn lift(&mut self, at: f64) -> Result<(SnapshotId, Placed), SnapshotError> {
        let (placed, id) = self.at_place(at).ok_or(SnapshotError::NothingPlaced { at })?;
        let snapshot = Arc::make_mut(&mut self.snapshots).get_mut(&id).expect("it was found there");
        Arc::make_mut(snapshot).placed.retain(|other| *other != placed);
        Ok((id, placed))
    }

    fn at_place(&self, at: f64) -> Option<(Placed, SnapshotId)> {
        self.placed().into_iter().find(|(placed, _)| (placed.at - at).abs() <= NEAR)
    }
}
