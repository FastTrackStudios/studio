//! Recall safes: the parts of a strip that no snapshot changes, kept with
//! the song. They hold for a recall, a compare and the places the song goes
//! to a snapshot by itself.
//!
//! A snapshot is put back as [`MixSnapshots::but_safe`] says it: with what
//! is safe as the mix has it now, so nothing there differs and nothing of it
//! is changed.

use alloc::{collections::BTreeSet, sync::Arc, vec::Vec};

use effect_chains::Owner as Chain;
use mixer::StripId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use track::TrackId;

use crate::{Category, Mix, MixSnapshots, Snapshot, SnapshotError, StripMix, capture};

/// A strip, and what of it no snapshot changes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Safe {
    pub strip: StripId,
    pub only: BTreeSet<Category>,
}

/// The strip whose effects `chain` holds.
fn strip_of(chain: Chain) -> Option<StripId> {
    match chain {
        Chain::Track(track) | Chain::Input(track) => Some(track.into()),
        Chain::Master => Some(StripId::MASTER),
        Chain::Item(_) | Chain::Monitoring | Chain::Mastering => None,
    }
}

impl StripMix {
    /// This one, with `only` as `now` has them.
    fn with_parts(self, now: &StripMix, only: &BTreeSet<Category>) -> StripMix {
        let mut out = self;
        for category in only {
            match category {
                Category::Volume => {
                    (out.gain, out.trim) = (now.gain, now.trim);
                    (out.volume_locked, out.locked_level) = (now.volume_locked, now.locked_level);
                }
                Category::Pan => (out.pan, out.panning) = (now.pan, now.panning),
                Category::Width => out.width = now.width,
                Category::Mute => out.muted = now.muted,
                Category::Solo => out.soloed = now.soloed,
                Category::Polarity => out.inverted = now.inverted,
                Category::Sends | Category::FxEnabled | Category::FxParams | Category::FxState | Category::Automation => {}
            }
        }
        out
    }
}

impl MixSnapshots {
    /// Every strip with something safe on it, in strip order.
    #[must_use]
    pub fn safes(&self) -> &[Safe] {
        &self.safes
    }

    /// Whether no snapshot changes `category` of `strip`.
    #[must_use]
    pub fn is_safe(&self, strip: StripId, category: Category) -> bool {
        self.safes.iter().any(|safe| safe.strip == strip && safe.only.contains(&category))
    }

    /// These, with `safes` in place of theirs.
    #[must_use]
    pub fn with_safes(mut self, safes: impl IntoIterator<Item = Safe>) -> MixSnapshots {
        let mut all = Vec::new();
        for safe in safes {
            put(&mut all, safe.strip, &safe.only);
        }
        self.safes = Arc::new(all);
        self
    }

    /// These once `track` is gone: a new track of its number is born with
    /// nothing safe.
    #[must_use]
    pub fn without_track(mut self, track: TrackId) -> MixSnapshots {
        if self.safes.iter().any(|safe| safe.strip == track.into()) {
            Arc::make_mut(&mut self.safes).retain(|safe| safe.strip != track.into());
        }
        self
    }

    pub(crate) fn set_safe(&mut self, strips: &BTreeSet<StripId>, only: &BTreeSet<Category>, mix: Mix) -> Result<(), SnapshotError> {
        let tracks = strips.iter().filter_map(|strip| match strip {
            StripId::Track(track) => Some(*track),
            StripId::Master(_) => None,
        });
        if let Some(track) = tracks.into_iter().find(|track| mix.tracks.get(*track).is_none()) {
            return Err(SnapshotError::NoSuchTrack { track });
        }
        for strip in strips {
            put(Arc::make_mut(&mut self.safes), *strip, only);
        }
        Ok(())
    }

    /// `snapshot`, with everything safe in it as `mix` has it now.
    #[must_use]
    pub fn but_safe(&self, snapshot: &Snapshot, mix: Mix) -> Snapshot {
        let mut out = snapshot.clone();
        if self.safes.is_empty() {
            return out;
        }
        let now = capture(snapshot.name.clone(), None, Some(&snapshot.only), mix);
        for Safe { strip, only } in self.safes.iter() {
            let (kept, there) = match strip {
                StripId::Track(track) => (out.strips.get_mut(track), now.strips.get(track)),
                StripId::Master(_) => (out.master.as_mut(), now.master.as_ref()),
            };
            // Nothing of it is in the snapshot, or it's gone.
            let Some((kept, there)) = kept.zip(there) else { continue };
            *kept = kept.with_parts(there, only);
            if let StripId::Track(track) = strip
                && only.contains(&Category::Sends)
            {
                out.sends.retain(|send| send.from != *track);
                out.sends.extend(now.sends.iter().filter(|send| send.from == *track).cloned());
                as_now(&mut out.parents_off, &now.parents_off, |off| off == track);
            }
            if only.contains(&Category::FxEnabled) {
                let here = |chain: Chain| strip_of(chain) == Some(*strip);
                out.fx.retain(|_, fx| !here(fx.chain));
                out.fx
                    .extend(now.fx.iter().filter(|(_, fx)| here(fx.chain)).map(|(id, fx)| (*id, fx.clone())));
                as_now(&mut out.chains_off, &now.chains_off, |chain| here(*chain));
            }
        }
        out
    }
}

/// Those of `kept` that are `ours` as `now` has them.
fn as_now<T: Ord + Copy>(kept: &mut Option<BTreeSet<T>>, now: &Option<BTreeSet<T>>, ours: impl Fn(&T) -> bool) {
    if let (Some(kept), Some(now)) = (kept, now) {
        kept.retain(|one| !ours(one));
        kept.extend(now.iter().copied().filter(|one| ours(one)));
    }
}

/// `strip`'s safe parts are `only` (none: it has none any more). A state put
/// back clears the parameters, so all about its effects is safe or none is.
fn put(safes: &mut Vec<Safe>, strip: StripId, only: &BTreeSet<Category>) {
    safes.retain(|safe| safe.strip != strip);
    if only.is_empty() {
        return;
    }
    let mut only = only.clone();
    if !only.is_disjoint(&Category::fx()) {
        only.append(&mut Category::fx());
    }
    let at = safes.partition_point(|safe| safe.strip < strip);
    safes.insert(at, Safe { strip, only });
}
