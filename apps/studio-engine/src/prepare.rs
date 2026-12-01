//! Preparing the project open now with the golden template (old Studio's
//! prepare on open): `golden-template`'s pure `prepare`, given the media's
//! audio and fresh ids, its actions run as one step (one undo).

use std::collections::BTreeSet;

use audio_item::AudioItem;
use golden_template::{Golden, Heard, ItemAudio};
use item::{Item, ItemId, Items};
use media::{MediaStore, MediaStoreRef};
use project::ProjectState;

/// An item's audio from the media store: its whole source, and where in
/// it the item plays.
struct Media<'a> {
    media: &'a MediaStoreRef,
    items: &'a Items,
}

impl Heard for Media<'_> {
    fn item(&self, id: ItemId) -> Option<ItemAudio> {
        let item: &Item = self.items.get(id)?;
        let audio = AudioItem::from_data(&item.data)?;
        // Loaded already when the project plays it; loaded here if not.
        let decoded = self.media.audio(audio.source.clone()).or_else(|| {
            self.media.load(audio.source.clone()).ok()?;
            self.media.audio(audio.source.clone())
        })?;
        let channels = (0..decoded.channel_count()).map(|n| decoded.channel(n).to_vec()).collect();
        Some(ItemAudio {
            rate: decoded.info.rate,
            source: channels,
            offset: item.offset,
            length: item.length * item.rate,
        })
    }
}

/// What preparing did: how many actions it ran as one step, and what it
/// found and couldn't carry.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct PrepareReport {
    pub actions: usize,
    pub notes: Vec<String>,
}

/// New ids for what preparing adds: random, none already in the project.
fn fresh(state: &ProjectState) -> impl FnMut() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u64(std::process::id().into());
    let mut next = hasher.finish() >> 16;
    let used: BTreeSet<u64> = state
        .tracks
        .all()
        .iter()
        .map(|t| t.id.0)
        .chain(state.routing.sends().iter().map(|s| s.id.0))
        .chain(state.items.all().iter().map(|i| i.id.0))
        .collect();
    move || loop {
        next = next.wrapping_add(1);
        if !used.contains(&next) {
            return next;
        }
    }
}

/// The actions preparing `state` takes, and what it noted.
pub(crate) fn actions(state: &ProjectState, golden: &Golden, media: &MediaStoreRef, guide: guide::Options) -> Result<golden_template::Prepared, golden_template::PrepareError> {
    let heard = Media { media, items: &state.items };
    let mut fresh = fresh(state);
    golden_template::prepare_with(state, golden, &heard, &mut fresh, guide)
}

/// The guide's actions alone, for the song as it is now.
pub(crate) fn regenerate_guide(state: &ProjectState, golden: &Golden, media: &MediaStoreRef) -> Result<Vec<project::ProjectAction>, golden_template::PrepareError> {
    let heard = Media { media, items: &state.items };
    let mut fresh = fresh(state);
    golden_template::guide::regenerate(state, &mut fresh, golden, &heard)
}
