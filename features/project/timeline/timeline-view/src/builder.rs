//! The arrangement's items, made on a thread of their own: what's derived
//! from the project's items (each item's row, its preview, the folders'
//! spans, the hits) and every item drawn, from the newest of what the view
//! asked for. Neither is a frame's to wait for: 25,000 items made again
//! after an edit is tens of milliseconds, where a frame at 240 Hz has four.
//! The view keeps drawing what it has until what it asked for is made, then
//! takes it (a frame or a few later, as an edit made elsewhere arrives).
//!
//! A host that draws on its own clock (a test, a headless bench, a clip)
//! makes them in place instead ([`Apart`] not given), so what it draws after
//! an input is what the input made, frame for frame.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use crate::prelude::dioxus_vdom::ScopeId;
use ::theme::look::Look;
use arrangement_canvas::{Run, Shown};
use project::ProjectState;
use timeline::Timeline;
use timeline_view_model::EnvelopeLaneView;

use crate::arrangement_view::{ArrangeRowKind, Derived, LaneBand};
use crate::canvas::{Below, ItemsFrom, ShownMemo, Stores};
use mixer_view_model::Strip as Track;

/// Given by a host: whether its window draws on the display's clock (the
/// arrangement's items made on a thread of their own) or on its own (in
/// place, frame for frame: a test, a headless bench, a clip).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Apart(pub bool);

/// The last desktop layout, for a plan worked out in this window.
/// Preparing it populates only the cache. The normal request still has to
/// match the song, view, wave revision and look before the layout is used.
#[derive(Clone, Default)]
pub struct Planned {
    template: Arc<Mutex<Option<Template>>>,
    pub(crate) drawn: Arc<std::sync::atomic::AtomicUsize>,
}

struct Template {
    cache: std::sync::Weak<Mutex<Layouts>>,
    job: Job,
}

impl Planned {
    /// Number of item rows supplied to the most recent arrangement frame.
    pub fn drawn(&self) -> usize {
        self.drawn.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// On the planning worker. A closed view or an unrelated layout has
    /// nothing to prepare. Keep other kinds of edits on the usual path.
    pub fn prepare(&self, before: &ProjectState, after: &ProjectState) {
        let (cache, mut job) = {
            let template = self.template.lock().unwrap_or_else(PoisonError::into_inner);
            let Some(template) = &*template else { return };
            let Some(cache) = template.cache.upgrade() else { return };
            (cache, template.job.clone())
        };
        if !job.project.items.shares(&before.items) || !job.takes.is_empty() || !job.kinds.is_empty() {
            return;
        }
        job.project.items = after.items.clone();
        job.project.editing = after.editing.clone();
        job.project.compings = after.compings.clone();
        job.inputs.0.project.items = after.items.clone();
        job.inputs.0.project.editing = after.editing.clone();
        job.inputs.0.project.compings = after.compings.clone();
        let built = build(
            &job,
            job.asked,
            (&mut Default::default(), &mut Default::default()),
            &Default::default(),
        );
        let (inputs, look) = (job.inputs.clone(), job.look.clone());
        let made = Made { built, job: Arc::new(job) };
        let old = cache.lock().unwrap_or_else(PoisonError::into_inner).insert(inputs, look, made);
        drop(old);
    }
}

/// What a build is made from.
#[derive(Clone)]
pub(crate) struct Job {
    /// The view's existing invalidation inputs, including wave revision,
    /// zoom, row plan and the identities of the project item pages.
    pub inputs: (crate::arrangement_view::DerivedFrom, u64),
    /// Which ask this is: the newest made is the one the view uses.
    pub asked: u64,
    pub project: ProjectState,
    pub timeline: Timeline,
    pub look: Arc<Look>,
    pub tracks: Vec<Track>,
    pub shut: Vec<track::TrackId>,
    pub plan: Vec<(ArrangeRowKind, f32, f32)>,
    pub takes: Vec<LaneBand>,
    /// Each track with a lane for each kind of item, by its guid.
    pub kinds: HashMap<String, Vec<String>>,
    pub envelopes: HashMap<String, Vec<EnvelopeLaneView>>,
    pub waves: Option<(media::PeakStoreRef, Option<media::MediaStoreRef>, u64, f64)>,
    /// Where lighting items' pictures come from (the host's maker).
    pub pictures: Option<crate::arrangement_view::ItemPictures>,
}

/// What a build made.
#[derive(Clone)]
pub(crate) struct Built {
    pub asked: u64,
    pub derived: Derived,
    pub items: Arc<Vec<Shown>>,
    pub runs: Arc<Vec<Run>>,
}

/// One pending layout per window. Repeated zooms replace the waiting
/// snapshot, and building the song always has priority over its hit areas.
#[derive(Default)]
struct Pending {
    song: Option<Job>,
    geometry: Option<Publish>,
    /// An earlier layout is shown again: what the builder keeps is to be
    /// brought to it, once nothing else waits.
    behind: bool,
}

#[derive(Default)]
pub(crate) struct Layout {
    pub kept: std::cell::RefCell<crate::geometry::Kept>,
    pub offline: std::cell::RefCell<(u64, HashMap<media::MediaId, bool>)>,
}

pub(crate) struct Published {
    pub key: u64,
    pub geometry: Option<Arc<tool::Geometry>>,
    pub elapsed: std::time::Duration,
    /// Whether a staff on screen wasn't engraved yet, its notes left out.
    pub waits: bool,
}

pub(crate) type Publish = Box<dyn FnOnce(&Layout) -> Published + Send>;

enum Work {
    Song(Box<Job>),
    Geometry(Publish),
    CatchUp,
}

impl Pending {
    fn next(&mut self) -> Option<Work> {
        if let Some(job) = self.song.take() {
            return Some(Work::Song(Box::new(job)));
        }
        if let Some(make) = self.geometry.take() {
            return Some(Work::Geometry(make));
        }
        std::mem::take(&mut self.behind).then_some(Work::CatchUp)
    }
}

type Layouts = Recent<(crate::arrangement_view::DerivedFrom, u64), Look, Made>;

/// A layout, and what it was made from.
#[derive(Clone)]
struct Made {
    built: Built,
    job: Arc<Job>,
}

/// What one build keeps for the next, and the job it's as of.
#[derive(Default)]
struct Keeps {
    items: timeline_view_model::ItemsMemo,
    around: Around,
    shown: std::cell::RefCell<ShownMemo>,
    of: Option<Arc<Job>>,
}

impl Keeps {
    fn build(&mut self, job: &Arc<Job>) -> Built {
        let built = build(job, job.asked, (&mut self.items, &mut self.around), &self.shown);
        self.of = Some(job.clone());
        built
    }

    /// As of `job`, whose layout is shown again without a build (an undo):
    /// the next edit then makes only what it changes, not what the undo
    /// took back as well. Whether there was anything to do.
    fn catch_up(&mut self, job: &Arc<Job>) -> bool {
        if self.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, job)) {
            return false;
        }
        let _span = tracing::info_span!("arrangement.catch_up").entered();
        drop(self.build(job));
        true
    }
}

/// The thread, the ask waiting for it, and what it made last.
pub(crate) struct Builder {
    recent: Arc<Mutex<Layouts>>,
    waiting: Arc<(Mutex<Pending>, std::sync::Condvar)>,
    made: Arc<Mutex<Option<Built>>>,
    published: Arc<Mutex<Option<Published>>>,
    /// Builds the view is done with, let go here (25,000 rows and drawings
    /// freed is a frame's worth of work).
    retired: Arc<Mutex<Vec<Built>>>,
    stop: Arc<std::sync::atomic::AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Builder {
    /// A builder that, once it has made a build, marks `scope` to render
    /// again with `wake` (callable from any thread).
    pub(crate) fn start(planned: Option<Planned>, wake: Arc<dyn Fn(ScopeId) + Send + Sync>, scope: ScopeId) -> Builder {
        let waiting: Arc<(Mutex<Pending>, std::sync::Condvar)> = Arc::default();
        let made: Arc<Mutex<Option<Built>>> = Arc::default();
        let published = Arc::default();
        let results: Arc<Mutex<Option<Published>>> = Arc::clone(&published);
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let retired: Arc<Mutex<Vec<Built>>> = Arc::default();
        let (asks, out, stopping, done_with) = (waiting.clone(), made.clone(), stop.clone(), retired.clone());
        let recent: Arc<Mutex<Layouts>> = Arc::default();
        let layouts = recent.clone();
        let thread = std::thread::Builder::new()
            .name("arrangement".into())
            .spawn(move || {
                let mut keeps = Keeps::default();
                let layout = Layout::default();
                loop {
                    let work = {
                        let (lock, ready) = &*asks;
                        let mut waiting = lock.lock().unwrap_or_else(PoisonError::into_inner);
                        loop {
                            if stopping.load(std::sync::atomic::Ordering::Acquire) {
                                return;
                            }
                            if let Some(job) = waiting.next() {
                                break job;
                            }
                            waiting = ready.wait(waiting).unwrap_or_else(PoisonError::into_inner);
                        }
                    };
                    // Layouts nobody draws any more, let go once this work is
                    // handed over: freeing one takes as long as an edit's build.
                    let mut old = None;
                    match work {
                        Work::Song(job) => {
                            if let Some(planned) = &planned {
                                let large = job
                                    .project
                                    .editing
                                    .groups()
                                    .iter()
                                    .any(|g| g.tracks.len().saturating_mul(g.events.len()) >= 4096);
                                let next = large.then(|| Template {
                                    cache: Arc::downgrade(&layouts),
                                    job: (*job).clone(),
                                });
                                let old = std::mem::replace(&mut *planned.template.lock().unwrap_or_else(PoisonError::into_inner), next);
                                drop(old);
                            }
                            // Do all the heavy work outside the lock. The view
                            // can take the opposite side while this runs.
                            let cached = layouts.lock().unwrap_or_else(PoisonError::into_inner).get(&job.inputs, &job.look);
                            let built = if let Some(Made { mut built, .. }) = cached {
                                asks.0.lock().unwrap_or_else(PoisonError::into_inner).behind = true;
                                built.asked = job.asked;
                                built.derived.revision = job.asked;
                                built
                            } else {
                                let job: Arc<Job> = Arc::from(job);
                                let built = keeps.build(&job);
                                let made = Made {
                                    built: built.clone(),
                                    job: job.clone(),
                                };
                                old = layouts.lock().unwrap_or_else(PoisonError::into_inner).insert(
                                    job.inputs.clone(),
                                    job.look.clone(),
                                    made,
                                );
                                built
                            };
                            *out.lock().unwrap_or_else(PoisonError::into_inner) = Some(built);
                        }
                        Work::Geometry(make) => {
                            let geometry = make(&layout);
                            let replaced = results.lock().unwrap_or_else(PoisonError::into_inner).replace(geometry);
                            drop(replaced);
                        }
                        Work::CatchUp => {
                            let shown = layouts.lock().unwrap_or_else(PoisonError::into_inner).front().map(|made| made.job);
                            if let Some(job) = shown {
                                keeps.catch_up(&job);
                            }
                            // Nothing new to show: nobody is woken.
                            continue;
                        }
                    }
                    wake(scope);
                    drop(old);
                    drop(std::mem::take(&mut *done_with.lock().unwrap_or_else(PoisonError::into_inner)));
                }
            })
            .ok();
        Builder {
            recent,
            waiting,
            made,
            published,
            retired,
            stop,
            thread,
        }
    }

    /// A return to one of the two completed layouts can be drawn in this
    /// frame. Never wait for a busy builder, even while it publishes.
    pub(crate) fn reuse(&self, from: &crate::arrangement_view::DerivedFrom, rows: u64, look: &Arc<Look>, number: u64) -> Option<Built> {
        let Made { mut built, .. } = self.recent.try_lock().ok()?.get(&(from.clone(), rows), look)?;
        let (lock, ready) = &*self.waiting;
        lock.lock().unwrap_or_else(PoisonError::into_inner).behind = true;
        ready.notify_one();
        built.asked = number;
        built.derived.revision = number;
        tracing::debug!(target: "studio::edits", phase = "arrangement reused", "edit");
        Some(built)
    }

    /// Ask for a build of `job` (replacing one not started yet).
    pub(crate) fn ask(&self, job: Job) {
        let (lock, ready) = &*self.waiting;
        lock.lock().unwrap_or_else(PoisonError::into_inner).song = Some(job);
        ready.notify_one();
    }

    pub(crate) fn publish(&self, make: Publish) {
        let (lock, ready) = &*self.waiting;
        lock.lock().unwrap_or_else(PoisonError::into_inner).geometry = Some(make);
        ready.notify_one();
    }

    pub(crate) fn take_geometry(&self) -> Option<Published> {
        self.published.lock().unwrap_or_else(PoisonError::into_inner).take()
    }

    /// `built`, done with: let go on the builder's thread.
    pub(crate) fn retire(&self, built: Built) {
        self.retired.lock().unwrap_or_else(PoisonError::into_inner).push(built);
    }

    /// What was made since the last look, if anything.
    pub(crate) fn take(&self) -> Option<Built> {
        self.made.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

impl Drop for Builder {
    fn drop(&mut self) {
        self.stop.store(true, std::sync::atomic::Ordering::Release);
        self.waiting.1.notify_all();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What a shut folder's waveforms are drawn by besides its items: its
/// tracks' drums, the hits and the take lanes. Numbered, for the next build
/// to know them unchanged.
#[derive(Default)]
struct Around {
    roles: Arc<HashMap<String, crate::canvas::FolderRole>>,
    hits: Arc<Vec<timeline_view_model::hits::HitMark>>,
    lanes: Arc<HashMap<String, crate::canvas::TrackLanes>>,
    number: u64,
}

impl Around {
    fn number(&mut self, derived: &Derived) -> u64 {
        if self.roles != derived.roles || self.hits != derived.hits || self.lanes != derived.lanes {
            *self = Around {
                roles: derived.roles.clone(),
                hits: derived.hits.clone(),
                lanes: derived.lanes.clone(),
                number: self.number + 1,
            };
        }
        self.number
    }
}

/// `job` made: what's derived from its items, and every item drawn.
fn build(
    job: &Job,
    revision: u64,
    (items, around): (&mut timeline_view_model::ItemsMemo, &mut Around),
    shown: &std::cell::RefCell<ShownMemo>,
) -> Built {
    let _span = tracing::info_span!("arrangement.build", items = job.project.items.all().len()).entered();
    let derived = Derived::of(&job.project, &job.timeline, &job.look, &job.tracks, &job.shut, revision, items);
    let (row_of, lane_height) = crate::canvas::row_index(&job.tracks, &job.plan, &job.envelopes, &job.takes);
    let heights = crate::canvas::row_heights(job.tracks.len(), &job.plan);
    let below = Below {
        folders: Some((&derived.folders, around.number(&derived))),
        selected_hits: None,
        takes: &job.takes,
        kinds: &job.kinds,
        envelopes: &job.envelopes,
        lanes: &derived.lanes,
        roles: &derived.roles,
        hits: &derived.hits,
        strips: &derived.strips,
        fields: &derived.fields,
        tempo: derived.tempo,
        faces: &derived.faces,
        pictures: job.pictures.as_ref().zip(derived.show.as_ref()),
        concert: job.timeline.view.concert,
    };
    let waves = job.waves.as_ref().map(|(store, media, version, scale)| {
        (
            Stores {
                scale: *scale,
                store,
                media: media.as_ref(),
            },
            *version,
        )
    });
    let from = ItemsFrom {
        look: &job.look,
        tracks: &job.tracks,
        row_of: &row_of,
        lane_height: &lane_height,
        heights: &heights,
        items: &derived.items,
        spans: &derived.spans,
        previews: &derived.previews,
        below: &below,
        waves,
        renders: None,
    };
    let (drawn, runs) = crate::canvas::draw_items(&from, shown);
    Built {
        asked: job.asked,
        derived,
        items: drawn,
        runs,
    }
}

/// Two layouts per worker, so returning to either side of a step only
/// exchanges shared handles. Keep the look alive with its pointer key.
struct Recent<K, L, V>(std::collections::VecDeque<(K, Arc<L>, V)>);

impl<K, L, V> Default for Recent<K, L, V> {
    fn default() -> Self {
        Self(std::collections::VecDeque::with_capacity(2))
    }
}

impl<K: PartialEq, L, V: Clone> Recent<K, L, V> {
    fn get(&mut self, key: &K, look: &Arc<L>) -> Option<V> {
        let at = self
            .0
            .iter()
            .position(|(prior, theme, _)| Arc::ptr_eq(theme, look) && key == prior)?;
        self.0.swap(0, at);
        Some(self.0[0].2.clone())
    }

    /// The one made or returned to last.
    fn front(&self) -> Option<V> {
        self.0.front().map(|(.., value)| value.clone())
    }

    fn insert(&mut self, key: K, look: Arc<L>, built: V) -> Option<(K, Arc<L>, V)> {
        let old = (self.0.len() == 2).then(|| self.0.pop_back()).flatten();
        self.0.push_front((key, look, built));
        old
    }
}

/// A window building in place has the same two layouts as the worker.
/// Downstream drawing keys still advance on a swap, but stay put when
/// the window reads its current layout again.
pub(crate) struct Inline<K, L, V> {
    recent: Recent<K, L, V>,
    revision: u64,
}

impl<K, L, V> Default for Inline<K, L, V> {
    fn default() -> Self {
        Self {
            recent: Recent::default(),
            revision: 0,
        }
    }
}

impl<K: PartialEq, L, V: Clone> Inline<K, L, V> {
    pub(crate) fn read(&mut self, key: &K, look: &Arc<L>, build: impl FnOnce(u64) -> V) -> (u64, V)
    where
        K: Clone,
    {
        if let Some((prior, theme, value)) = self.recent.0.front()
            && Arc::ptr_eq(theme, look)
            && key == prior
        {
            return (self.revision, value.clone());
        }
        self.revision += 1;
        let value = self.recent.get(key, look).unwrap_or_else(|| {
            let value = build(self.revision);
            self.recent.insert(key.clone(), look.clone(), value.clone());
            value
        });
        (self.revision, value)
    }
}

#[test]
fn inline_history_reuses_both_layouts_and_invalidates_drawing_only_on_change() {
    let mut layouts = Inline::default();
    let look = Arc::new(());
    assert_eq!(layouts.read(&1, &look, |_| "original"), (1, "original"));
    assert_eq!(layouts.read(&1, &look, |_| panic!()), (1, "original"));
    assert_eq!(layouts.read(&2, &look, |_| "cut"), (2, "cut"));
    assert_eq!(layouts.read(&1, &look, |_| panic!()), (3, "original"));
    assert_eq!(layouts.read(&2, &look, |_| panic!()), (4, "cut"));
    assert_eq!(layouts.read(&2, &Arc::new(()), |_| "new look"), (5, "new look"));
    assert_eq!(layouts.read(&1, &look, |_| "evicted"), (6, "evicted"));
}

#[test]
fn alternating_views_build_twice_and_a_changed_zoom_or_look_rebuilds() {
    let mut recent = Recent::default();
    let look = Arc::new(());
    let calls = std::cell::Cell::new(0);
    let mut ask = |step, zoom, look: &Arc<()>| {
        recent.get(&(step, zoom), look).unwrap_or_else(|| {
            calls.set(calls.get() + 1);
            recent.insert((step, zoom), look.clone(), calls.get());
            calls.get()
        })
    };
    for _ in 0..10 {
        assert_eq!(ask(0, 1, &look), 1);
        assert_eq!(ask(1, 1, &look), 2);
    }
    assert_eq!(ask(1, 2, &look), 3);
    assert_eq!(ask(1, 2, &Arc::new(())), 4);
    assert_eq!(ask(0, 1, &look), 5);
}

/// Every item and shut folder drawn with what earlier builds kept is drawn
/// as by a build that kept nothing, whatever was edited between; and a folder
/// nothing changed in keeps its waveforms.
#[test]
fn a_build_that_keeps_what_did_not_change_draws_what_a_new_one_does() {
    use item::{Item, ItemAction, ItemId};
    use project::ProjectAction;
    use track::{Track as SongTrack, TrackAction, TrackId};

    const KIT: TrackId = TrackId(1);
    const KEYS: TrackId = TrackId(4);
    let tracks = [
        (1, "Drums", None),
        (2, "Kick", Some(KIT)),
        (3, "Snare", Some(KIT)),
        (4, "Keys", None),
        (5, "Organ", Some(KEYS)),
    ];
    let items = [(10, 2, 0.0), (11, 2, 4.0), (12, 3, 0.5), (13, 5, 1.0), (14, 5, 8.0)].map(|(id, track, at)| {
        let mut item = Item::new(ItemId(id), TrackId(track), audio_item::KIND, at, 1.0);
        item.data = audio_item::AudioItem::new(format!("{track}.wav")).to_data();
        item
    });
    let song = ProjectState::from_parts(
        tracks.map(|(id, name, parent)| SongTrack {
            parent,
            ..SongTrack::new(TrackId(id), name)
        }),
        items,
    );
    let peaks = Arc::new(media::MediaPeaks::of(&media::Decoded::new(8_000, 8_000, vec![vec![0.5; 8_000]])));
    let store = media::FakePeakStore::new();
    store.on_peaks(move |_| Some(peaks.clone()));
    let store: media::PeakStoreRef = Arc::new(store);
    let look = Look::fts();
    let shut = vec![KIT, KEYS];
    let mut timeline = Timeline::default();
    timeline.view.folded = shut.clone();
    let job = |project: &ProjectState| {
        let strips = mixer_view_model::strips(project, Some(&timeline));
        let (tracks, _) = mixer_view_model::visible(&strips, &shut);
        Job {
            inputs: Default::default(),
            asked: 1,
            project: project.clone(),
            timeline: timeline.clone(),
            look: look.clone(),
            plan: (0..tracks.len())
                .map(|row| (ArrangeRowKind::Track(row), row as f32 * 40.0, 40.0))
                .collect(),
            tracks,
            shut: shut.clone(),
            takes: Vec::new(),
            kinds: HashMap::new(),
            envelopes: HashMap::new(),
            waves: Some((store.clone(), None, 1, 1.0)),
            pictures: None,
        }
    };
    let drawn = |built: &Built| -> Vec<_> {
        let of = |shown: &Shown| {
            (
                (shown.id.clone(), shown.row, shown.start.to_bits(), shown.length.to_bits()),
                (shown.key, shown.values.key(), shown.name.clone(), shown.look),
                shown.wave.as_ref().map(|wave| wave.key()),
            )
        };
        built.items.iter().map(of).collect()
    };
    let wave = |built: &Built, id: &str| {
        let shown = built.items.iter().find(|shown| &*shown.id == id).expect("a folder's span");
        Arc::as_ptr(shown.wave.as_ref().expect("its waveforms")).cast::<()>()
    };
    let mut keeps = Keeps::default();
    let mut built = keeps.build(&Arc::new(job(&song)));
    let moved = |id, track, position| {
        let (id, track) = (ItemId(id), TrackId(track));
        ProjectAction::from(ItemAction::MoveItem { id, track, position })
    };
    let quieter = {
        let mut audio = audio_item::AudioItem::new("5.wav");
        audio.gain = 0.5;
        ItemAction::SetItemData {
            id: ItemId(13),
            data: audio.to_data(),
        }
    };
    let renamed = TrackAction::RenameTrack {
        id: KIT,
        name: "Kit".into(),
    };
    // Each with whether the keys' waveforms are as they were.
    let edits: [(ProjectAction, bool); 5] = [
        (moved(11, 2, 5.0), true),
        (renamed.into(), true),
        (quieter.into(), false),
        (moved(12, 5, 3.0), false),
        (ItemAction::RemoveItem { id: ItemId(10) }.into(), true),
    ];
    let mut song = song;
    for (edit, same) in edits {
        let before = Arc::new(job(&song));
        song = song.apply(&edit).expect("applies");
        let job = Arc::new(job(&song));
        // Made, undone (the layout before it shown again) and made once
        // more: what's kept follows all three.
        keeps.build(&job);
        assert!(keeps.catch_up(&before), "{edit:?}");
        assert!(!keeps.catch_up(&before), "already there");
        let next = keeps.build(&job);
        let new = build(&job, 2, (&mut Default::default(), &mut Default::default()), &Default::default());
        assert!(!next.items.is_empty());
        assert_eq!(drawn(&next), drawn(&new), "{edit:?}");
        assert_eq!(wave(&next, "folded:4:1") == wave(&built, "folded:4:1"), same, "{edit:?}");
        built = next;
    }
}
