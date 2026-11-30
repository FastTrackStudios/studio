//! The fake keeps set playback's promises.

use set_playback_fake::InstantSet;

set_playback_conformance::suite!(|| InstantSet::new(set_playback_conformance::RATE), |set: &InstantSet, frames| set
    .advance(frames));
