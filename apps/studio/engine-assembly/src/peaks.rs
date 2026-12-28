//! Peaks for every audio item's media, built off the audio thread as the
//! project gains them: what the arrangement draws its waveforms from.
//!
//! A thread of its own takes each media id once and builds it through the
//! peak store (from a current cache, or read from the file, its progress a
//! job). A new media folder (another session) asks for all of them again.

use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
};

use media::MediaId;
use project::ProjectState;

pub(crate) struct Builder {
    pub(crate) analysis: Option<editing_engine::AnalysisWorker>,
    asking: mpsc::Sender<(u64, Vec<MediaId>)>,
    song: Arc<AtomicU64>,
    asked: Mutex<(HashSet<MediaId>, Option<item::Items>)>,
    /// Whether any are built ([`crate::Config::peaks`]).
    on: bool,
    pub(crate) paused: std::sync::atomic::AtomicBool,
}

impl Builder {
    /// A builder for `peaks`, its thread started. The thread ends when the
    /// builder is dropped. A thread that couldn't start builds nothing:
    /// items draw their blocks, and everything else works.
    pub(crate) fn start(
        peaks: Arc<architect::Traced<peak_store::PeakFiles>>,
        jobs: jobs::JobsRef,
        on: bool,
        preparation: editing_engine::Preparation,
        levels: std::sync::Weak<render_engine::levels::Levels>,
        busy: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Builder {
        let busy = Arc::new(busy);
        let analysis = on.then(|| {
            let playing = busy.clone();
            preparation.start(
                jobs.clone(),
                move || !playing(),
                realtime_thread::lower_current,
                move |tracks, idle| {
                    if let Some(levels) = levels.upgrade() {
                        levels.prepare(tracks, idle);
                    }
                },
            )
        });
        let (asking, asked) = mpsc::channel::<(u64, Vec<MediaId>)>();
        let song = Arc::new(AtomicU64::new(0));
        let current = Arc::downgrade(&song);
        let _ = std::thread::Builder::new().name("peaks".into()).spawn(move || {
            use jobs::Jobs as _;
            for (generation, batch) in asked {
                let same_song = || current.upgrade().is_some_and(|s| s.load(Ordering::Acquire) == generation);
                let total = batch.len() as u64;
                let job = jobs.start("Loading waveforms".into(), total, false);
                for (index, id) in batch.into_iter().enumerate() {
                    // Media that can't be read draws no waveform; its item
                    // still plays (or is offline) as it would.
                    if !same_song() {
                        break;
                    }
                    let _ = peaks.0.build_when(id, || {
                        while same_song() && busy() {
                            std::thread::sleep(std::time::Duration::from_millis(100));
                        }
                        same_song()
                    });
                    // The worker owns the job until the entire batch finishes.
                    let _ = jobs.progress(job, index as u64 + 1, total);
                }
                jobs.finish(job);
            }
        });
        Builder {
            analysis,
            asking,
            song,
            asked: Mutex::default(),
            on,
            paused: Default::default(),
        }
    }

    /// Build the peaks of every audio item's media in `project` not asked
    /// for yet.
    #[tracing::instrument(skip_all, name = "peaks.want")]
    pub(crate) fn want(&self, project: &ProjectState) {
        if !self.on || self.paused.load(Ordering::Acquire) {
            return;
        }
        if let Some(worker) = &self.analysis {
            worker.want(project)
        }
        let mut batch = Vec::new();
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let (asked, seen) = &mut *asked;
        changed_audio(seen.as_ref(), &project.items, |item| {
            if let Some(audio) = audio_item::AudioItem::from_data(&item.data)
                && asked.insert(audio.source.clone())
            {
                batch.push(audio.source);
            }
        });
        *seen = Some(project.items.clone());
        if !batch.is_empty() {
            // A stopped worker leaves items without a waveform.
            let _ = self.asking.send((self.song.load(Ordering::Acquire), batch));
        }
    }

    /// Ask again for everything (the media folder changed).
    pub(crate) fn forget(&self) {
        if let Some(worker) = &self.analysis {
            worker.forget()
        }
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        self.song.fetch_add(1, Ordering::Release);
        asked.0.clear();
        asked.1 = None;
    }
}

/// Moving or trimming an item leaves its source map alone. Compare only
/// changed pages, and decode only new or replaced audio maps. Forgetting
/// the media folder clears the previous read along with the source ids.
fn changed_audio(before: Option<&item::Items>, now: &item::Items, mut visit: impl FnMut(&item::Item)) {
    let audio = |item: &item::Item| item.kind == audio_item::KIND;
    let Some(before) = before else {
        for item in now.all().iter().filter(|item| audio(item)) {
            visit(item);
        }
        return;
    };
    if before.shares(now) {
        return;
    }
    for &id in now.changed_since(before).iter() {
        let Some(item) = now.get(id).filter(|item| audio(item)) else {
            continue;
        };
        if !before.get(id).is_some_and(|old| audio(old) && old.data.shares(&item.data)) {
            visit(item);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::changed_audio;
    use item::{Item, ItemId, Items};
    use track::TrackId;

    #[test]
    fn moving_a_clip_decodes_no_sources_and_replacing_one_decodes_one() {
        let make = |n, name| audio_item::AudioItem::new(name).item(ItemId(n), TrackId(1), n as f64, 1.);
        let clip = make(1, "one.wav");
        let original = Items::from_items((1..=25736).map(|n| Item {
            id: ItemId(n),
            ..clip.clone()
        }));
        let count = |old: Option<&Items>, now: &Items| {
            let mut visited = 0;
            changed_audio(old, now, |_| visited += 1);
            visited
        };
        assert_eq!(count(None, &original), 25736);
        assert_eq!(count(Some(&original), &original), 0);
        let mut moved = original.clone();
        moved.update_one(ItemId(1), |old| {
            Some(Item {
                position: 3.,
                ..old.clone()
            })
        });
        assert_eq!(count(Some(&original), &moved), 0);
        assert_eq!(count(Some(&moved), &original), 0);
        let mut replaced = moved.clone();
        replaced.restore(ItemId(1), Some(make(1, "two.wav")));
        assert_eq!(count(Some(&moved), &replaced), 1);
        let mut deleted = replaced.clone();
        deleted.restore(ItemId(1), None);
        assert_eq!(count(Some(&replaced), &deleted), 0);
        assert_eq!(count(Some(&deleted), &replaced), 1);
        assert_eq!(count(None, &deleted), 25735);
    }
}
