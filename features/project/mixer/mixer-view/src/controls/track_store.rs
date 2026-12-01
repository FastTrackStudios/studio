//! Where a control gets its track from.
//!
//! Two things have to be true at once, and they pull in opposite
//! directions. A control must render from *live* state — mute the track from
//! REAPER's own menu and the button in the app has to light without anybody
//! asking the backend again. And a control must be renderable with **no**
//! backend at all: the theme exporter, the panel tests and the browser
//! playground all draw mixer strips with no DAW attached.
//!
//! So the state and the wire are separated. [`TrackStore`] is a plain map of
//! strip key to the view model's [`Strip`] (old `daw_proto::Track`'s
//! fields), held in a Signal and read from context: a test or a playground
//! seeds it by hand. [`use_strips`] is the only piece that feeds it: the
//! rows the view model built from the project, reseeded whenever the
//! project the mixer was handed changes. (Old Studio applied the engine's
//! `TrackEvent`s one by one; the project's new state is the update now.)

use std::collections::HashMap;

use mixer_view_model::Strip as Track;

use crate::controls::Drafts;
use crate::prelude::*;

/// Every track the UI knows about, by GUID.
///
/// `Copy`, because a Dioxus `Signal` is: handlers take it by value and
/// closures do not have to clone it.
#[derive(Clone, Copy, PartialEq)]
pub struct TrackStore {
    tracks: Signal<HashMap<String, Track>>,
    /// The values the UI is holding mid-gesture. Consulted on the way in:
    /// an inbound change for a held track is the echo of our own write, and
    /// applying it would fight the finger — see [`crate::controls::Drafts`].
    drafts: Drafts,
    /// Track guids in project order.
    ///
    /// The meter frame is indexed by *position*, not by guid — one frame
    /// carries the whole mixer, which is what makes it cheap — so something
    /// has to know which position is which track. Kept here because this is
    /// the thing that already learns about adds, removes and moves; kept as
    /// a cached vector rather than derived per frame because it is read
    /// thirty times a second and changes about never.
    order: Signal<Vec<String>>,
}

impl Default for TrackStore {
    /// Same scope requirement as [`TrackStore::new`] — it is the same
    /// constructor. Present so the store reads like any other value type.
    fn default() -> Self {
        Self::new()
    }
}

impl TrackStore {
    /// An empty store. Must be called inside a component scope — it owns a
    /// Signal.
    pub fn new() -> Self {
        Self {
            tracks: Signal::new(HashMap::new()),
            drafts: Drafts::new(),
            order: Signal::new(Vec::new()),
        }
    }

    /// Track guids in project order — position `i` is the track the meter
    /// frame's `tracks[i]` describes.
    pub fn order(&self) -> Vec<String> {
        self.order.read().clone()
    }


    /// Recompute the order from the tracks themselves.
    ///
    /// By `Track::index`, which is the same order `Tracks::all` returns and
    /// therefore the order the meter frame is indexed in. Called whenever
    /// the set of tracks or their indices could have changed — an add, a
    /// remove, a move — because getting this wrong is silent: every meter
    /// still moves, they are just each pointing at the wrong track.
    fn reorder(&mut self) {
        let mut by_index: Vec<(u32, String)> = self
            .tracks
            .read()
            .values()
            .map(|t| (t.index, t.guid.clone()))
            .collect();
        by_index.sort_unstable();
        self.order
            .set(by_index.into_iter().map(|(_, g)| g).collect());
    }

    /// The values the UI is holding. A control writes its drag here and
    /// reads it back the same frame; its release writes it to the project.
    pub fn drafts(&self) -> Drafts {
        self.drafts
    }

    /// What to render for this track's volume: the UI's own in-flight value
    /// while one exists, the engine's otherwise.
    pub fn volume(&self, guid: &str) -> f64 {
        self.drafts
            .volume(guid)
            .or_else(|| self.track(guid).map(|t| t.volume))
            .unwrap_or(0.0)
    }

    /// The same for pan, which a drag owns the same way.
    pub fn pan(&self, guid: &str) -> f64 {
        self.drafts
            .pan(guid)
            .or_else(|| self.track(guid).map(|t| t.pan))
            .unwrap_or(0.0)
    }

    /// Replace everything with the project's current track list.
    ///
    /// The seeding read, and deliberately a *replace*: a track removed while
    /// the app was not listening must not survive the reseed.
    pub fn seed(&mut self, tracks: impl IntoIterator<Item = Track>) {
        self.tracks
            .set(tracks.into_iter().map(|t| (t.guid.clone(), t)).collect());
        self.reorder();
    }

    /// Reseed from the project's new rows, unless they're the same.
    ///
    /// A held value (a fader mid-drag) is not overwritten: the store keeps
    /// the engine's value and [`TrackStore::volume`] reads the draft first,
    /// so the echo of our own write never drags the cap back. Rows that
    /// moved on carry every released drag's write, so those drafts retire.
    pub fn update(&mut self, tracks: &[Track]) {
        let same = {
            let held = self.tracks.peek();
            held.len() == tracks.len() && tracks.iter().all(|t| held.get(&t.guid) == Some(t))
        };
        if !same {
            self.seed(tracks.iter().cloned());
            self.drafts.landed();
        }
    }

    /// One track, if the store has it.
    pub fn track(&self, guid: &str) -> Option<Track> {
        self.tracks.read().get(guid).cloned()
    }
}

/// The store from context, creating and providing one if this is the first
/// asker.
///
/// Provide-or-consume rather than provide-only: a control has to draw
/// wherever it is put, including a test that mounts one button and nothing
/// else. An empty store renders an unmuted button, which is the right thing
/// to show before the project has answered.
pub fn use_track_store() -> TrackStore {
    use_hook(|| match try_consume_context::<TrackStore>() {
        Some(store) => store,
        None => provide_context(TrackStore::new()),
    })
}

/// One track from the store, re-read whenever it changes.
///
/// A [`Memo`] rather than a plain read so a control only re-renders when
/// *its* track moves — a 40-track project should not redraw every strip
/// because one fader did.
pub fn use_track(guid: String) -> Memo<Option<Track>> {
    let store = use_track_store();
    // `use_reactive!`, not a plain closure: hooks run once, so a closure
    // capturing `guid` would pin the memo to whichever track the component
    // first rendered. A strip that reorders, or a list without keys, then
    // shows one track's name over another's mute.
    use_memo(use_reactive!(|guid| store.track(&guid)))
}

/// The store first, the prop as the seed.
///
/// Both panels render from a `Track` prop but follow the track stream:
/// reading colour and name off the prop left the band and the plate a poll
/// behind the buttons beside them — a recolour in REAPER took up to two
/// seconds to arrive. This is that dance in one place: the memo holds the
/// live track when the store has it, and the caller borrows the seed
/// until the first event lands (or forever, in a test that seeds nothing):
///
/// ```ignore
/// let live = use_live_track(&props.track);
/// let live = live.read();
/// let track = live.as_ref().unwrap_or(&props.track);
/// ```
///
/// Returns the memo rather than an owned `Track` so a strip does not
/// deep-clone its track (guid, name, lane names…) on every render — with
/// meters running that was a clone per strip per frame.
pub fn use_live_track(seed: &Track) -> Memo<Option<Track>> {
    use_track(seed.guid.clone())
}

/// Keep `store` fed from the project's rows: seeded at once, reseeded
/// whenever they change. Call once, high up: a strip's worth of controls
/// share the one store.
pub fn use_strips(mut store: TrackStore, strips: Vec<Track>) {
    // Seeded during the first render, so the first frame draws the strips.
    use_hook(|| store.update(&strips));
    use_effect(use_reactive!(|strips| store.update(&strips)));
}
