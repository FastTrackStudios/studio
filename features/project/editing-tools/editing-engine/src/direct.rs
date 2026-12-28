//! The item player feeding one static strip. Decline anything that
//! needs the mix graph, a tuned voice, or a fresh file decode.
use item::{Item, ItemEnvelopes};
use media::{MediaStore as _, MediaStoreRef};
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
            let audio = audio_item::AudioItem::from_data(&item.data)?;
            self.media.audio(audio.source)?;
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
