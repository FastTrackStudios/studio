//! Looking where someone else looks: the stretch of the song their window
//! shows, and a window that keeps to it until its own person moves it.

use alloc::vec::Vec;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use timeline::{TimelineAction, View};

/// The stretch of the song someone's window shows, in seconds: a phone and a
/// wide screen show the same bars, each at its own zoom.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Looking {
    pub from: f64,
    pub to: f64,
}

impl Looking {
    /// What a window `width` pixels wide shows; none before it's laid out.
    #[must_use]
    pub fn at(view: &View, width: f64) -> Option<Looking> {
        let here = Looking {
            from: view.scroll,
            to: view.scroll + width / view.zoom,
        };
        here.is_somewhere().then_some(here)
    }

    pub(crate) fn is_somewhere(&self) -> bool {
        self.from.is_finite() && self.to.is_finite() && self.from >= 0.0 && self.to > self.from
    }
}

/// What a window that follows does next.
#[derive(Debug, Clone, PartialEq)]
pub enum Next {
    Stay,
    Go(Vec<TimelineAction>),
    /// Its own person moved it: it follows no longer.
    LetGo(Vec<TimelineAction>),
}

/// A window following someone.
#[derive(Debug, Clone, Default)]
pub struct Follower {
    /// Where this put the view: its left edge and zoom.
    put: Option<(f64, f64)>,
    /// Whether the view kept to this window's own playhead before.
    kept_playhead: bool,
}

impl Follower {
    /// What the window does now: `theirs` is where whoever it follows looks,
    /// none when it follows nobody or they show no arrangement.
    pub fn next(&mut self, follows: bool, theirs: Option<Looking>, view: &View, width: f64) -> Next {
        if !follows {
            let was = self.put.take().is_some();
            return if was {
                self.back(view).map_or(Next::Stay, |action| Next::Go([action].into()))
            } else {
                Next::Stay
            };
        }
        let is_here = |(scroll, zoom): (f64, f64)| (view.scroll - scroll).abs() * zoom < 1.0 && (view.zoom / zoom - 1.0).abs() < 1e-3;
        if self.put.is_some_and(|put| !is_here(put)) {
            self.put = None;
            return Next::LetGo(self.back(view).into_iter().collect());
        }
        let Some(theirs) = theirs.filter(|theirs| width > 0.0 && theirs.is_somewhere()) else {
            return Next::Stay;
        };
        let mut go = Vec::new();
        if self.put.is_none() {
            self.kept_playhead = view.follow;
            if view.follow {
                go.push(TimelineAction::SetFollow { on: false });
            }
        }
        let zoom = (width / (theirs.to - theirs.from)).clamp(timeline::MIN_ZOOM, timeline::MAX_ZOOM);
        if !self.put.is_some_and(|_| is_here((theirs.from, zoom))) {
            go.push(TimelineAction::SetZoom { zoom });
            go.push(TimelineAction::ScrollTo { at: theirs.from });
        }
        if go.is_empty() {
            return Next::Stay;
        }
        self.put = Some((theirs.from, zoom));
        Next::Go(go)
    }

    /// The view keeps to the playhead again, if it did.
    fn back(&mut self, view: &View) -> Option<TimelineAction> {
        (core::mem::take(&mut self.kept_playhead) && !view.follow).then_some(TimelineAction::SetFollow { on: true })
    }
}
