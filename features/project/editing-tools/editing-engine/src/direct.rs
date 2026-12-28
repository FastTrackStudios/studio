//! The item player feeding one static strip. Decline anything that
//! needs the mix graph, a tuned voice, or an unbounded file decode.
use item::{Item, ItemEnvelopes};
use media::MediaStoreRef;
use project::{Project as _, ProjectRef, ProjectState, lanes::Owner};
use time::{SampleRate, Seconds};
use track::TrackId;

type Gains = fn(&ProjectState, TrackId, bool) -> Option<(f32, [f32; 4])>;
type Block<'a> = dyn FnMut(&[f32]) -> bool + 'a;
pub struct Direct {
    pub project: ProjectRef,
    pub media: MediaStoreRef,
    pub rate: SampleRate,
    pub gains: Gains,
    pub curves: fn(&ProjectState) -> ItemEnvelopes,
    pub play: super::glue::Render,
}

impl Direct {
    pub fn snapshot(&self, folder: &std::sync::Mutex<String>) -> Option<render::SongNow> {
        let state = self.project.state();
        let key = direct_key(&state)?;
        let items = state.items.all();
        let media = audio_item::sources(items)
            .filter(|s| !s.is_empty())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .map(str::to_owned)
            .collect();
        Some(render::SongNow {
            key,
            media,
            title: String::new(),
            folder: folder.lock().ok()?.clone(),
            items_end: items.iter().map(|item| item.end()).fold(0., f64::max),
            selection: None,
            tracks: state.tracks,
            marks: state.marks,
        })
    }

    pub fn stream(&self, track: TrackId, after: bool, end: f64, consume: &mut Block<'_>) -> Option<()> {
        let state = self.project.state();
        let (trim, [ll, lr, rl, rr]) = (self.gains)(&state, track, after)?;
        if after && state.effects.chain(effect_chains::Owner::Track(track)).is_some() {
            return None;
        }
        let items: Vec<&Item> = state.items.on(track).collect();
        if items.is_empty()
            || items
                .iter()
                .any(|i| i.muted || i.kind != audio_item::KIND || state.effects.chain(effect_chains::Owner::Item(i.id)).is_some())
        {
            return None;
        }
        let pieces = audio_item::comp::pieces(items, state.compings.get(Owner::Track(track)), |id| {
            state.compings.get(Owner::Item(id))
        });
        let mut start = end;
        for item in &pieces {
            if item.data.keys().any(|key| key.starts_with("tune:")) {
                return None;
            }
            start = start.min(item.position);
        }
        let mut remaining = self.rate.samples(Seconds(end)).0;
        let mut block = [0f32; 1024];
        let silence = |mut n: i64, consume: &mut Block<'_>| -> Option<()> {
            let zeros = [0f32; 8192];
            while n > 0 {
                let frames = n.min(4096);
                if !consume(&zeros[..frames as usize * 2]) {
                    return None;
                }
                n -= frames;
            }
            Some(())
        };
        let first = self.rate.samples(Seconds(start)).0;
        if first < 0 || first >= remaining {
            return None;
        }
        silence(first, consume)?;
        remaining -= first;
        (self.play)(&self.media, self.rate, &pieces, &(self.curves)(&state), &mut |left, right| {
            let frames = left.len().min(remaining as usize);
            if frames > block.len() / 2 || frames > right.len() {
                return Err("unexpected player block".into());
            }
            for ((pair, l), r) in block.chunks_exact_mut(2).zip(left).zip(right) {
                let l = l * trim;
                let r = r * trim;
                pair[0] = ll * l + lr * r;
                pair[1] = rl * l + rr * r;
            }
            if !consume(&block[..frames * 2]) {
                return Err("measurement superseded".into());
            }
            remaining -= frames as i64;
            Ok(())
        })
        .ok()?;
        silence(remaining, consume)
    }
}

/// The inputs to the direct player and the strip. Serializing a
/// ProjectState first converts it to owned Parts, copying every item.
/// Borrow the slices and feed the cache key without that conversion.
fn direct_key(state: &project::ProjectState) -> Option<u64> {
    use std::io::Write as _;
    let mut hash = blake3::Hasher::new();
    let fields = (
        state.items.all(),
        state.tracks.all(),
        &state.tempo,
        &state.marks,
        state.compings.all(),
        &state.automation,
        &state.automation_items,
        &state.groups,
        &state.mixer,
        &state.routing,
        &state.effects,
    );
    {
        let mut writer = std::io::BufWriter::new(&mut hash);
        serde_json::to_writer(&mut writer, &fields).ok()?;
        writer.flush().ok()?;
    }
    Some(u64::from_le_bytes(hash.finalize().as_bytes()[..8].try_into().ok()?))
}

#[cfg(test)]
#[test]
fn direct_key_follows_a_strip_change() {
    let mut state = project::ProjectState::default();
    let before = direct_key(&state).unwrap();
    state.mixer.master.gain = 0.75;
    assert_ne!(direct_key(&state).unwrap(), before);
}
