//! The plug-in shell: nice-plug around the sampler's [`DocumentPlayer`].
//!
//! ```text
//! host timeline ─ timeline::read_timeline ─ annotator thread ─ set_document ─┐
//! (timeline-notes.draft/1, main thread)                          (Arc<Schedule>)  │
//! CLAP transport ─┐                                                         ▼
//! CLAP notes in ──┴─ process ─ DocumentPlayer::process ─ document bank: the timeline, ahead of the transport
//!                                                      └ live bank: live input, on the patch's live version
//! ```
//!
//! - **Audio thread** (`process`): `try_lock`s the player (the loader swaps
//!   one in), loads the published schedule, collects the block's notes
//!   into a list made at activation, plays. No allocation, no I/O, no call
//!   to the host.
//! - **Loader thread** (from `activate`): loads the patch once and makes
//!   three banks of it sharing one sample cache (the document's, the live
//!   input's, the seek worker's), then swaps the player in. Until then the
//!   plug-in is silent.
//! - **Main thread**: the timeline ([`crate::timeline`]).
//!
//! **Offline.** When the host renders offline (CLAP's `render`), every
//! start is rebuilt exactly in its block: a render from the middle is the
//! render from the top, sample for sample, from its first frame.
//!
//! **Latency.** None: a note's lead is read ahead from the timeline, not
//! delayed into the host's compensation. Live plays at once.

use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, Weak};

use clap_extensions::timeline_notes::{
    FTS_EXT_TIMELINE_NOTES, FTS_EXT_TIMELINE_NOTES_2, HostTimelineNotesClient, PluginTimelineNotesVtable,
};
use nice_plug::prelude::*;
use nice_plug::wrapper::clap::{clap_host, clap_plugin};
use sampler_bank::{BlockTransport, DocumentPlayer, Input, LiveEvent, Schedule, SeekPolicy, TrackDocument, annotate};
use sampler_dsp::spec::LibrarySpec;

use crate::patch::{INSTRUMENT, PATCH_ENV, PatchFile};
use crate::rig::{Rig, Switches, program_at};

/// Work the audio thread asks the main thread for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Task {
    /// See whether the timeline moved, and read it if so: for a host that
    /// can't tell the plug-in (REAPER, through its extension).
    CheckTimeline,
    /// Load the patch the saved state names now.
    OpenPatch,
    /// Something the project saves was changed (a pedal's patch, the
    /// window): write it to the state and tell the host.
    Changed,
}

/// How often (frames of audio) an unclaimed timeline is checked: a quarter
/// second at 48 kHz.
const CHECK_TIMELINE_FRAMES: usize = 12_000;

/// The most notes one block keeps (more are dropped).
const MAX_EVENTS: usize = 2048;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the audio thread, the loader, the annotator and the host's main
/// thread share.
pub struct Shared {
    me: Weak<Shared>,
    /// The player; the audio thread `try_lock`s it each block.
    player: Mutex<Option<DocumentPlayer>>,
    /// The schedule to play. Swapped whole by the annotator; the audio
    /// thread `try_lock`s it at a block's start and keeps an `Arc`.
    schedule: Mutex<Option<Arc<Schedule>>>,
    /// Schedules replaced while the audio thread still held them: freed
    /// here, later, never on the audio thread.
    retired: Mutex<Vec<Arc<Schedule>>>,
    /// The document last annotated, and its version.
    document: Mutex<Option<Read>>,
    published: AtomicU64,
    /// The document version whose schedule is in `schedule` (0: none).
    scheduled: AtomicU64,
    /// The latest document version read from the timeline (0: none): an
    /// offline render waits until it's `scheduled`.
    wanted: AtomicU64,
    /// The loaded patch's spec (for annotation), once loaded.
    spec: Mutex<Option<LibrarySpec>>,
    loaded: AtomicBool,
    /// The loader thread is done, loaded or not (a patch that doesn't open
    /// never sets `loaded`): what an offline render waits for.
    load_ended: AtomicBool,
    /// The last load came to nothing: the next activation tries it again.
    load_failed: AtomicBool,
    /// Which load is the latest: a host may activate twice in a row (REAPER
    /// does, realtime then offline), and only the last load's player plays.
    load_generation: AtomicU64,
    rate: AtomicU32,
    host: AtomicPtr<clap_host>,
    client: Mutex<Option<HostTimelineNotesClient>>,
    read_revision: AtomicU64,
    claimed: AtomicBool,
    /// What the last load made of the patch's rig, for the audio thread to
    /// take.
    fresh: Mutex<Option<Fresh>>,
    /// How many frames late the rig plays: what the host is told.
    latency: AtomicU32,
    /// What the audio thread let go of, freed by another thread.
    left: Arc<Mutex<crate::replay::Left>>,
    /// The rate, longest block and render mode it was last activated for.
    activated: Mutex<Option<(u32, usize, bool)>>,
    /// The patch last asked for: its file, and what it was built for.
    asked: Mutex<Option<(PathBuf, u32, usize, bool)>>,
    /// Where the timeline switches patch, at frames: swapped whole by the
    /// annotator, an `Arc` taken by the audio thread.
    switches: Mutex<Arc<Switches>>,
    retired_switches: Mutex<Vec<Arc<Switches>>>,
    /// What the editor shows.
    pub(crate) status: Arc<crate::editor::Status>,
    /// A bank of the patch that plays nothing: it decodes samples into the
    /// shared cache, note by note, articulation by articulation.
    warmer: Mutex<Option<sampler_bank::SamplerBank>>,
    /// What the patch file says of effect tails.
    patch_tails: Mutex<crate::replay::EffectTails>,
    /// Live input came: warm the keyboard (the audio thread's word).
    live_asked: AtomicBool,
    live_warmed: AtomicBool,
}

/// A patch's rig as the loader built it: none when the patch names none,
/// which takes the last patch's away.
struct Fresh {
    rig: Option<Rig>,
    /// The rig's replay thread (effect tails at a start).
    replay: Option<Arc<crate::replay::Worker>>,
}

/// What the annotator makes a schedule of: the document, its notes' typed
/// articulations, and the timeline's program changes `(qn, program)`.
#[derive(Clone)]
pub(crate) struct Read {
    pub document: TrackDocument,
    pub typed: Vec<crate::articulation::Typed>,
    pub programs: Vec<(f64, u8)>,
}

impl Shared {
    fn new() -> Arc<Shared> {
        Arc::new_cyclic(|me| Shared {
            me: me.clone(),
            player: Mutex::new(None),
            schedule: Mutex::new(None),
            retired: Mutex::new(Vec::new()),
            document: Mutex::new(None),
            published: AtomicU64::new(0),
            scheduled: AtomicU64::new(0),
            wanted: AtomicU64::new(0),
            spec: Mutex::new(None),
            loaded: AtomicBool::new(false),
            load_ended: AtomicBool::new(true),
            load_failed: AtomicBool::new(false),
            load_generation: AtomicU64::new(0),
            rate: AtomicU32::new(0),
            host: AtomicPtr::new(std::ptr::null_mut()),
            client: Mutex::new(None),
            read_revision: AtomicU64::new(0),
            claimed: AtomicBool::new(false),
            fresh: Mutex::new(None),
            latency: AtomicU32::new(0),
            left: Arc::new(Mutex::new(crate::replay::Left::new())),
            activated: Mutex::new(None),
            asked: Mutex::new(None),
            switches: Mutex::new(Arc::new(Switches::new())),
            retired_switches: Mutex::new(Vec::new()),
            status: Arc::new(crate::editor::Status::new()),
            warmer: Mutex::new(None),
            patch_tails: Mutex::new(crate::replay::EffectTails::On),
            live_asked: AtomicBool::new(false),
            live_warmed: AtomicBool::new(false),
        })
    }

    pub(crate) fn myself(&self) -> Option<Arc<Shared>> {
        self.me.upgrade()
    }
    /// How many loads were started, once the last has ended.
    #[cfg(test)]
    pub(crate) fn loads(&self) -> u64 {
        while !self.load_ended.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.load_generation.load(Ordering::Acquire)
    }
    pub(crate) fn host(&self) -> *const clap_host {
        self.host.load(Ordering::Acquire)
    }
    pub(crate) fn client(&self) -> Option<HostTimelineNotesClient> {
        *lock(&self.client)
    }
    pub(crate) fn set_client(&self, client: Option<HostTimelineNotesClient>) {
        *lock(&self.client) = client;
    }
    pub(crate) fn read_revision(&self) -> u64 {
        self.read_revision.load(Ordering::Acquire)
    }
    pub(crate) fn set_read_revision(&self, revision: u64) {
        self.read_revision.store(revision, Ordering::Release);
    }
    /// The host stopped sending the timeline's events: all input is live.
    pub fn claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }
    pub(crate) fn set_claimed(&self, claimed: bool) {
        self.claimed.store(claimed, Ordering::Release);
    }

    /// The track's document: annotated against the loaded patch and
    /// published (any thread but the audio thread). Kept, so a patch that
    /// loads later, or a new sample rate, annotates it then.
    pub(crate) fn set_document(&self, read: Read) {
        self.wanted.fetch_max(read.document.version, Ordering::AcqRel);
        *lock(&self.document) = Some(read);
        self.annotate();
    }

    /// No timeline: the next block plays live.
    pub(crate) fn clear_document(&self) {
        *lock(&self.document) = None;
        self.wanted.store(0, Ordering::Release);
        self.publish(None);
    }

    fn annotate(&self) {
        let Some(Read { document, typed, programs }) = lock(&self.document).clone() else {
            return;
        };
        if !self.loaded.load(Ordering::Acquire) {
            return; // the loader annotates it when the patch is in
        }
        let Some(spec) = lock(&self.spec).clone() else { return };
        let rate = self.rate.load(Ordering::Acquire);
        // Keyswitch notes and typed articulations, as the patch selects them.
        let document = crate::articulation::resolve(&document, &typed, &spec);
        self.warm(&document, crate::articulation::selector_at_rest(&spec));
        let schedule = annotate(&document, &spec, rate);
        if document.version < self.published.load(Ordering::Acquire) {
            return; // a newer one was published meanwhile
        }
        self.published.store(document.version, Ordering::Release);
        self.status.legato.store(schedule.legato_count as u32, Ordering::Relaxed);
        self.status.shorts.store(schedule.short_count as u32, Ordering::Relaxed);
        self.status.prefire_ms.store(
            (schedule.max_prefire_lead * 1000 / u64::from(rate.max(1))) as u32,
            Ordering::Relaxed,
        );
        tracing::info!(
            document.version = document.version,
            notes = schedule.note_count,
            legato = schedule.legato_count,
            shorts = schedule.short_count,
            max_prefire_ms = schedule.max_prefire_lead * 1000 / u64::from(rate.max(1)),
            "schedule published"
        );
        // The timeline's patch switches, on the document's frames.
        let mut switches: Switches = programs
            .iter()
            .map(|(qn, program)| (sampler_bank::document::qn_to_frame(&document.tempo, *qn, rate), *program))
            .collect();
        switches.sort_by_key(|(frame, _)| *frame);
        let old = std::mem::replace(&mut *lock(&self.switches), Arc::new(switches));
        let mut retired = lock(&self.retired_switches);
        retired.push(old);
        retired.retain(|s| Arc::strong_count(s) > 1);
        drop(retired);
        self.publish(Some(Arc::new(schedule)));
        self.scheduled.fetch_max(document.version, Ordering::AcqRel);
    }

    /// Decode what `document` plays: each note with the articulation in
    /// force on its channel when it starts, on the warmer. A sample not
    /// decoded would play silence. `selector` is the controller that selects
    /// one, and its value before any is sent.
    fn warm(&self, document: &TrackDocument, selector: (u8, u8)) {
        let mut slot = lock(&self.warmer);
        let Some(warmer) = slot.as_mut() else { return };
        let (selector, at_rest) = selector;
        let mut warmed = (0usize, std::collections::BTreeSet::new());
        for note in &document.notes {
            let articulation = document
                .ccs
                .iter()
                .rev()
                .find(|cc| cc.cc == selector && cc.chan == note.chan && cc.qn <= note.start_qn)
                .map_or(at_rest, |cc| cc.val);
            if !warmed.1.insert((articulation, note.pitch)) {
                continue;
            }
            warmer.cc(INSTRUMENT, selector, articulation);
            warmed.0 += warmer.warm_note(INSTRUMENT, note.pitch).bytes;
        }
        tracing::info!(notes = warmed.1.len(), mib = warmed.0 / (1 << 20), "the timeline's notes warmed");
    }

    /// Decode the opening articulation on every key, for live playing, once
    /// (on a thread of its own, asked by the audio thread when live input
    /// first comes). Until it's done, a live note not decoded yet is silent.
    fn warm_live(self: &Arc<Self>) {
        if self.live_warmed.swap(true, Ordering::AcqRel) {
            return;
        }
        let me = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("signal-clap-warm-live".into()).spawn(move || {
            let (selector, at_rest) = lock(&me.spec).as_ref().map_or((58, 0), crate::articulation::selector_at_rest);
            // The warmer a key at a time: the timeline's notes are decoded
            // on it too, and wait for a key at most.
            let bytes = (0..=127u8)
                .map(|note| {
                    lock(&me.warmer).as_mut().map_or(0, |warmer| {
                        warmer.cc(INSTRUMENT, selector, at_rest);
                        warmer.warm_note(INSTRUMENT, note).bytes
                    })
                })
                .sum::<usize>();
            tracing::info!(mib = bytes / (1 << 20), "live input: the opening articulation warmed, every key");
        });
        if let Err(e) = spawned {
            tracing::warn!(error = %e, "no thread to warm live playing");
        }
    }

    /// Offline: wait until the timeline last read is scheduled, so a render
    /// that starts the moment the host activated (REAPER) plays it from its
    /// first block. Not when the patch didn't load (nothing to schedule);
    /// a minute at most.
    pub(crate) fn wait_for_schedule(&self) {
        let started = std::time::Instant::now();
        while self.loaded.load(Ordering::Acquire) && self.wanted.load(Ordering::Acquire) > self.scheduled.load(Ordering::Acquire) {
            if started.elapsed() > std::time::Duration::from_secs(60) {
                tracing::warn!("offline: the timeline wasn't scheduled in a minute; rendering without it");
                return;
            }
            std::thread::sleep(std::time::Duration::from_micros(200));
        }
    }

    fn publish(&self, schedule: Option<Arc<Schedule>>) {
        let old = std::mem::replace(&mut *lock(&self.schedule), schedule);
        let mut retired = lock(&self.retired);
        retired.extend(old);
        retired.retain(|s| Arc::strong_count(s) > 1);
        drop(retired);
        crate::replay::Left::free(&self.left);
    }

    /// What a patch opened from now on is built for.
    pub(crate) fn activated_for(&self, rate: u32, max_block: usize, offline: bool) {
        *lock(&self.activated) = Some((rate, max_block, offline));
    }

    /// Load the patch at `path` for what the plug-in is activated for, on a
    /// thread of its own, unless that's the one it has (any thread but the
    /// audio thread's).
    pub(crate) fn open(self: &Arc<Self>, path: PathBuf) {
        let Some((rate, max_block, offline)) = *lock(&self.activated) else {
            return;
        };
        let mut asked = lock(&self.asked);
        // A player built for longer blocks plays shorter ones.
        if !self.load_failed.load(Ordering::Acquire)
            && asked
                .as_ref()
                .is_some_and(|(has, at, longest, bounce)| *has == path && *at == rate && *longest >= max_block && *bounce == offline)
        {
            return;
        }
        *asked = Some((path.clone(), rate, max_block, offline));
        self.loaded.store(false, Ordering::Release);
        self.load_ended.store(false, Ordering::Release);
        self.load_failed.store(false, Ordering::Release);
        let generation = self.load_generation.fetch_add(1, Ordering::AcqRel) + 1;
        drop(asked);
        // Offline (CLAP's `render`, set by the host before activating): no
        // deadline, so every start is rebuilt in its block, exactly. Live:
        // a long rebuild goes to the worker behind a short fade.
        let policy = if offline { SeekPolicy::EXACT } else { SeekPolicy::live(rate) };
        let shared = Arc::clone(self);
        let spawned = std::thread::Builder::new().name("signal-clap-loader".into()).spawn(move || {
            shared.load(path, rate, max_block, policy, generation);
            // Held, so no newer load starts between the look and the words.
            let _asked = lock(&shared.asked);
            if shared.load_generation.load(Ordering::Acquire) == generation {
                // The patch's drive wasn't there, say.
                shared.load_failed.store(!shared.loaded.load(Ordering::Acquire), Ordering::Release);
                shared.load_ended.store(true, Ordering::Release);
            }
        });
        if let Err(e) = spawned {
            tracing::error!(error = %e, "no loader thread");
            self.load_failed.store(true, Ordering::Release);
            self.load_ended.store(true, Ordering::Release);
        }
    }

    /// Whether `patch` (the saved state's word) is another than the one last
    /// asked for: the audio thread's look, which neither waits nor allocates.
    pub(crate) fn is_another(&self, patch: &str) -> bool {
        !patch.is_empty()
            && self
                .asked
                .try_lock()
                .is_ok_and(|asked| asked.as_ref().is_none_or(|(has, ..)| has.as_os_str() != patch))
    }

    /// The patch's three banks and its spec, loaded off the audio thread,
    /// then the player swapped in.
    /// `generation` is this load's: a newer one started since (the host
    /// activated again) wins, and this one stops before its player plays.
    fn load(&self, path: PathBuf, rate: u32, max_block: usize, policy: SeekPolicy, generation: u64) {
        let file = match PatchFile::open(&path) {
            Ok(file) => file,
            Err(e) => {
                tracing::error!(patch = %path.display(), error = %e, "the patch doesn't open");
                return;
            }
        };
        let mut patch = match file.load() {
            Ok(patch) => patch,
            Err(e) => {
                tracing::error!(error = %e, "the patch doesn't load");
                return;
            }
        };
        let mut document = file.bank(patch.clone(), rate);
        // The other banks read the document bank's samples. Nothing is
        // preloaded whole (a library's patch is gigabytes, most of it
        // articulations a part never plays): the warmer decodes what live
        // playing starts on now, and what the timeline plays when it's read.
        patch.shared_cache = document.cache_handle_for(INSTRUMENT);
        // Live playing's keyboard is warmed when live input first comes
        // ([`Shared::warm_live`]): a track only played back never pays for
        // it (Cinematic Studio Strings' 1st Violins: 3.4 GB).
        *lock(&self.warmer) = Some(file.bank(patch.clone(), rate));
        self.live_warmed.store(false, Ordering::Release);
        let mut live = file.bank(patch.clone(), rate);
        let mut shadow = file.bank(patch.clone(), rate);
        for bank in [&mut document, &mut live, &mut shadow] {
            bank.keep_finished_voices(KEPT_VOICES);
        }
        let spec = document.instrument_spec(INSTRUMENT);
        let player = match DocumentPlayer::new(INSTRUMENT, document, Some(live), max_block).with_worker(shadow, policy) {
            Ok(mut player) => {
                // The instance's live setting, as it is now (the audio
                // thread takes later changes).
                let setting = crate::live::LiveSetting::unpack(self.status.live.load(Ordering::Acquire));
                player.set_live_version(setting.on, setting.over);
                // Offline: a sample not resident yet is decoded where a note
                // needs it, never dropped while it warms.
                player.set_offline(policy == SeekPolicy::EXACT);
                player
            }
            Err(e) => {
                tracing::error!(error = %e, "no seek worker");
                return;
            }
        };
        let current = || self.load_generation.load(Ordering::Acquire) == generation;
        // The last patch's schedule isn't this one's: nothing plays by it
        // while the timeline is read against the new patch.
        if current() {
            self.publish(None);
        }
        let old = {
            let mut slot = lock(&self.player);
            if !current() {
                tracing::info!(patch = %path.display(), "a newer load replaced this one");
                return;
            }
            slot.replace(player)
        };
        drop(old);
        if let Some(spec) = spec.as_ref() {
            let own = spec.live_policy(None);
            self.status.patch_live.store(
                crate::live::pack_patch(own.transition_ms, own.legato_interval_max),
                Ordering::Release,
            );
        }
        *lock(&self.spec) = spec;
        // After the spec: warming reads which articulation it opens on.
        if let Some(me) = self.myself() {
            // Waits for the audio thread's word that live input came (a
            // flag it sets; it never calls out itself), and frees what that
            // thread let go of, till the next load's.
            let spawned = std::thread::Builder::new().name("signal-clap-live-watch".into()).spawn(move || {
                let weak = Arc::downgrade(&me);
                drop(me);
                while let Some(me) = weak.upgrade().filter(|me| me.load_generation.load(Ordering::Acquire) == generation) {
                    if me.live_asked.load(Ordering::Acquire) {
                        me.warm_live();
                    }
                    crate::replay::Left::free(&me.left);
                    drop(me);
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            });
            if let Err(e) = spawned {
                tracing::warn!(error = %e, "no thread to watch for live input");
            }
        }
        let tails = file
            .effect_tails
            .as_deref()
            .and_then(crate::replay::EffectTails::parse)
            .unwrap_or_default();
        *lock(&self.patch_tails) = tails;
        // Signal's rig after the sampler, when the patch names one.
        let mut fresh = Fresh { rig: None, replay: None };
        let mut names = Vec::new();
        if let Some(rig) = file.rig.as_ref() {
            match Rig::open(std::path::Path::new(rig), rate as f32, max_block) {
                Ok(mut rig) => {
                    // The patch last chosen in the window.
                    let chosen = self.status.rig_patch.read().unwrap_or_else(PoisonError::into_inner).clone();
                    if let Some(at) = rig.names().iter().position(|name| *name == chosen) {
                        rig.open_on(at);
                        rig.jump_to(at);
                    }
                    tracing::info!(patches = rig.len(), "rig ready");
                    // Effect tails at a start: a replay of its own, on a bank
                    // sharing the samples.
                    let worker = crate::rig::patches_in(std::path::Path::new(file.rig.as_deref().unwrap_or_default()))
                        .map(|patches| crate::replay::Replayer::new(patches, INSTRUMENT, file.bank(patch.clone(), rate), rate, max_block))
                        .and_then(|replayer| crate::replay::Worker::start(replayer, Arc::downgrade(&self.left)).map_err(|e| e.to_string()));
                    match worker {
                        Ok(worker) => fresh.replay = Some(Arc::new(worker)),
                        Err(e) => tracing::warn!(error = %e, "no effect tails at a start"),
                    }
                    names = rig.names();
                    fresh.rig = Some(rig);
                }
                Err(e) => tracing::error!(rig = %rig, error = %e, "the rig doesn't build"),
            }
        }
        if !current() {
            tracing::info!(patch = %path.display(), "a newer load replaced this one");
            return;
        }
        *self.status.patches.lock().unwrap_or_else(PoisonError::into_inner) = names;
        self.latency.store(fresh.rig.as_ref().map_or(0, Rig::latency), Ordering::Release);
        *lock(&self.fresh) = Some(fresh);
        crate::replay::Left::free(&self.left);
        *self.status.patch.lock().unwrap_or_else(PoisonError::into_inner) = path.display().to_string();
        self.rate.store(rate, Ordering::Release);
        if current() {
            self.loaded.store(true, Ordering::Release);
        }
        tracing::info!(patch = %path.display(), rate, max_block, "patch ready");
        self.annotate();
    }
}

/// Its persisted settings: the patch file, and the editor's window.
#[derive(Params)]
pub struct SignalParams {
    #[persist = "patch"]
    pub patch: RwLock<String>,
    /// Effect tails at a start: `on`, `off`, or empty for the patch's word.
    #[persist = "effect-tails"]
    pub effect_tails: Arc<RwLock<String>>,
    /// How live input plays (`crate::live`): `on`, `off`, with the
    /// instance's own transition and interval; empty: on, the patch's.
    #[persist = "live-version"]
    pub live_version: Arc<RwLock<String>>,
    /// The rig's patch chosen in the window, by name; empty: the rig's own.
    #[persist = "rig-patch"]
    pub rig_patch: Arc<RwLock<String>>,
    #[persist = "editor-state"]
    pub editor_state: Arc<nice_plug_dioxus::DioxusState>,
}

/// A program change the host sent as an event.
#[derive(Clone, Copy)]
struct Pedal {
    program: u8,
    /// Its frame in the block.
    at: u32,
    /// It came before the rig did.
    waited: bool,
}

/// Signal on a track.
pub struct SignalClap {
    params: Arc<SignalParams>,
    shared: Arc<Shared>,
    /// Interleaved stereo the player writes, made at activation.
    scratch: Vec<f32>,
    events: Vec<(u32, LiveEvent)>,
    /// The block's events the host marked live (`CLAP_EVENT_IS_LIVE`).
    marked: Vec<(u32, LiveEvent)>,
    /// The schedule it plays: the published one when the annotator isn't
    /// swapping it this very moment, else the last block's.
    current: Option<Arc<Schedule>>,
    /// Signal's rig after the sampler, once built.
    rig: Option<Rig>,
    /// The timeline's patch switches it plays by.
    switches: Arc<Switches>,
    /// Where the last block ended while playing: a block that starts
    /// elsewhere is a seek.
    next_pos: Option<i64>,
    /// A program change played live, till the rig is there to take it.
    live_program: Option<Pedal>,
    /// Where the host's controllers and wheel were last put, for the next
    /// patch's player (`DocumentPlayer::meet`).
    controllers: [u8; 120],
    wheel: u16,
    /// The engine renders offline (CLAP's `render`): a seek waits for its
    /// replay.
    offline: bool,
    /// The rig's patch last chosen by name (the window, the saved state).
    chosen: Option<usize>,
    /// The replay thread, taken from the loader.
    replay: Option<Arc<crate::replay::Worker>>,
    /// A replayed rig asked for, to come in at this frame (live).
    awaited: Option<i64>,
    /// The live setting the player last took, packed.
    applied_live: u64,
    /// The latency the host was last told.
    told_latency: u32,
    /// Frames since the unclaimed timeline was last checked.
    since_check: usize,
    /// Frames since the saved patch was last looked at.
    since_patch: usize,
    /// The rig left at a replay's arrival, fading out under the new one:
    /// `(rig, frames of its fade left)`.
    leaving: Option<(Rig, usize)>,
    /// The leaving rig's copy of the block's input.
    held: [Vec<f32>; 2],
}

impl Default for SignalClap {
    fn default() -> Self {
        let shared = Shared::new();
        Self {
            params: Arc::new(SignalParams {
                rig_patch: Arc::clone(&shared.status.rig_patch),
                patch: RwLock::new(String::new()),
                editor_state: crate::editor::window(),
                effect_tails: Arc::new(RwLock::new(String::new())),
                live_version: Arc::new(RwLock::new(String::new())),
            }),
            shared,
            scratch: Vec::new(),
            events: Vec::with_capacity(MAX_EVENTS),
            marked: Vec::with_capacity(MAX_EVENTS),
            current: None,
            rig: None,
            offline: false,
            chosen: None,
            replay: None,
            awaited: None,
            applied_live: u64::MAX,
            told_latency: 0,
            since_check: 0,
            since_patch: 0,
            leaving: None,
            held: [Vec::new(), Vec::new()],
            switches: Arc::new(Switches::new()),
            next_pos: None,
            live_program: None,
            controllers: [sampler_bank::UNMOVED; 120],
            wheel: 8192,
        }
    }
}

#[cfg(test)]
impl SignalClap {
    /// One block of `frames` through `rig` (its own from then on), the host
    /// playing from `pos` or stopped; `pedal`: a program change at a frame.
    pub(crate) fn rig_block(&mut self, rig: Option<Rig>, frames: usize, pos: Option<i64>, pedal: Option<(u32, u8)>) -> Vec<f32> {
        if let Some(rig) = rig {
            self.rig = Some(rig);
        }
        self.live_program = pedal.map(|(at, program)| Pedal {
            program,
            at,
            waited: false,
        });
        let (mut left, mut right) = (vec![0.5; frames], vec![0.5; frames]);
        let t = BlockTransport {
            playing: pos.is_some(),
            pos_frame: pos.unwrap_or(0),
            tempo_bpm: None,
        };
        self.play_rig(&mut [&mut left, &mut right], frames, &t);
        left
    }

    /// Which patch of its rig plays.
    pub(crate) fn rig_plays(&self) -> Option<usize> {
        self.rig.as_ref().map(Rig::playing)
    }

    pub(crate) fn saved(&self) -> &SignalParams {
        &self.params
    }
}

impl SignalClap {
    /// Its state shared with the threads (tests).
    #[cfg(test)]
    pub(crate) fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }

    /// A timeline the host offered but couldn't hand over (REAPER, through
    /// its extension) changes without a word to the plug-in: every quarter
    /// second, the main thread is asked to look (`revision` there, a read
    /// when it moved). A host that hands it over says what changed itself.
    pub(crate) fn check_timeline(&mut self, context: &mut impl ProcessContext<Self>, frames: usize) {
        if self.shared.status.version.load(Ordering::Relaxed) == 0 || self.shared.claimed() {
            return;
        }
        self.since_check += frames;
        if self.since_check >= CHECK_TIMELINE_FRAMES {
            self.since_check = 0;
            context.execute_gui(Task::CheckTimeline);
        }
    }

    /// A state loaded while it plays (a preset, the host's undo) may name
    /// another patch: looked for a few times a second, loaded off this
    /// thread.
    pub(crate) fn check_patch(&mut self, context: &mut impl ProcessContext<Self>, frames: usize) {
        self.since_patch += frames;
        if self.since_patch < CHECK_TIMELINE_FRAMES {
            return;
        }
        self.since_patch = 0;
        if self.params.patch.try_read().is_ok_and(|patch| self.shared.is_another(&patch)) {
            context.execute_background(Task::OpenPatch);
        }
        let status = &self.shared.status;
        // Its live setting.
        if let Ok(word) = self.params.live_version.try_read()
            && let Some(saved) = crate::live::LiveSetting::parse(&word)
        {
            status.live.store(saved.pack(), Ordering::Release);
        }
        if status.dirty.swap(false, Ordering::AcqRel) {
            context.execute_gui(Task::Changed);
        }
        // The rig's patch too, or one chosen while its rig was being built;
        // not while a pedal's is still to be saved.
        if self.rig.is_some()
            && status.keep.load(Ordering::Acquire) < 0
            && let (Ok(names), Ok(saved)) = (status.patches.try_lock(), self.params.rig_patch.try_read())
            && let Some(at) = names.iter().position(|name| *name == *saved)
            && self.chosen.and_then(|chosen| names.get(chosen)) != Some(&*saved)
        {
            self.chosen = Some(at);
            status.asked.store(at as i64, Ordering::Relaxed);
        }
    }
}

impl SignalClap {
    /// The patch to play: the saved one, else `SIGNAL_CLAP_PATCH`.
    fn patch_path(params: &SignalParams) -> Option<PathBuf> {
        let saved = params.patch.read().unwrap_or_else(PoisonError::into_inner).clone();
        let path = if saved.is_empty() {
            std::env::var(PATCH_ENV).unwrap_or_default()
        } else {
            saved
        };
        (!path.is_empty()).then(|| PathBuf::from(path))
    }
}

fn option_ptr_eq(a: Option<&Arc<Schedule>>, b: Option<&Arc<Schedule>>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => Arc::ptr_eq(a, b),
        (None, None) => true,
        _ => false,
    }
}

fn silence(output: &mut [&mut [f32]], frames: usize) {
    for channel in output.iter_mut() {
        channel[..frames].fill(0.0);
    }
}

impl Plugin for SignalClap {
    const NAME: &'static str = "Signal";
    const VENDOR: &'static str = "FastTrackStudio";
    const URL: &'static str = "https://fasttrackstudio.app";
    const EMAIL: &'static str = "";
    const VERSION: &'static str = env!("CARGO_PKG_VERSION");
    const AUDIO_IO_LAYOUTS: &'static [AudioIOLayout] = &[AudioIOLayout {
        main_input_channels: None,
        main_output_channels: NonZeroU32::new(2),
        ..AudioIOLayout::const_default()
    }];
    /// CCs too: CC1 and CC2 dynamics, CC58 articulations.
    const MIDI_INPUT: MidiConfig = MidiConfig::MidiCCs;
    type Editor = nice_plug_dioxus::editor::DioxusEditor;
    type SysExMessage = ();
    type BackgroundTask = Task;

    fn params(&self) -> Arc<dyn Params> {
        self.params.clone()
    }

    fn task_executor(&mut self) -> TaskExecutor<Self> {
        let shared = Arc::clone(&self.shared);
        let params = Arc::clone(&self.params);
        Box::new(move |task| match task {
            Task::CheckTimeline => shared.read_timeline(),
            Task::Changed => {
                shared.status.keep_choice();
                shared.tell_state_changed();
            }
            Task::OpenPatch => {
                if let Some(path) = SignalClap::patch_path(&params) {
                    shared.open(path);
                }
            }
        })
    }

    fn editor(&mut self, _executor: AsyncExecutor<Self>) -> Option<Self::Editor> {
        // The editor writes the saved effect-tails setting itself.
        *self.shared.status.effect_tails.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&self.params.effect_tails));
        *self.shared.status.live_version.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&self.params.live_version));
        nice_plug_dioxus::create_dioxus_editor_with_state(
            self.params.editor_state.clone(),
            Arc::clone(&self.shared.status),
            crate::editor::App,
        )
    }

    fn activate(&mut self, _layout: &AudioIOLayout, buffer: &BufferConfig, _context: &mut impl ActivateContext<Self>) -> bool {
        init_logging();
        // The saved live setting (restored before activation), for the
        // audio thread.
        let word = self.params.live_version.read().unwrap_or_else(PoisonError::into_inner).clone();
        let live = crate::live::LiveSetting::parse(&word).unwrap_or_else(|| {
            tracing::warn!(%word, "the saved live setting doesn't read: the default");
            crate::live::LiveSetting::default()
        });
        self.shared.status.live.store(live.pack(), Ordering::Release);
        let rate = buffer.sample_rate.round() as u32;
        let max_block = (buffer.max_buffer_size as usize).max(1);
        self.scratch.resize(max_block * 2, 0.0);
        self.held = [vec![0.0; max_block], vec![0.0; max_block]];
        let offline = buffer.process_mode == ProcessMode::Offline;
        self.offline = offline;
        tracing::info!(offline, max_block, rate, "activated");
        self.shared.activated_for(rate, max_block, offline);
        if let Some(path) = Self::patch_path(&self.params) {
            self.shared.open(path);
        }
        self.shared.activate_timeline();
        true
    }

    fn deactivate(&mut self) {
        self.shared.release_timeline();
    }

    fn process(&mut self, buffer: &mut Buffer, _aux: &mut AuxiliaryBuffers, context: &mut impl ProcessContext<Self>) -> ProcessStatus {
        let frames = buffer.samples();
        let output = buffer.as_slice();
        if frames == 0 || output.len() < 2 {
            return ProcessStatus::Normal;
        }
        if let Some((at, program)) = collect_events(context, &mut self.events, &mut self.marked, frames) {
            self.live_program = Some(Pedal {
                program,
                at,
                waited: false,
            });
        }
        // As they were before this block's, which the player hears itself. A
        // block it doesn't hear is in the next one's.
        let before = (self.controllers, self.wheel);
        for (_, event) in &self.events {
            match *event {
                // Not the channel's mode messages (all notes off…).
                LiveEvent::Cc { cc, value } if cc < 120 => self.controllers[usize::from(cc)] = value,
                LiveEvent::Cc {
                    cc: sampler_bank::RESET_ALL_CONTROLLERS,
                    ..
                } => {
                    sampler_bank::reset(&mut self.controllers);
                    self.wheel = 8192;
                }
                LiveEvent::Bend { raw } => self.wheel = raw,
                _ => {}
            }
        }
        self.check_timeline(context, frames);
        self.check_patch(context, frames);
        // Live input came: the keyboard is warmed off this thread.
        if !self.marked.is_empty() || (!self.events.is_empty() && (self.shared.claimed() || !t_playing(context))) {
            self.shared.live_asked.store(true, Ordering::Release);
        }
        // Offline there is no deadline: a render waits for the patch rather
        // than play its first notes into silence (a host renders at once
        // after activating; REAPER's bounce lost every note the load took).
        if self.offline {
            while !self.shared.load_ended.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_micros(200));
            }
            self.shared.wait_for_schedule();
        }
        if !self.shared.loaded.load(Ordering::Acquire) {
            silence(output, frames);
            return ProcessStatus::Normal;
        }
        let latency = self.shared.latency.load(Ordering::Acquire);
        if latency != self.told_latency {
            self.told_latency = latency;
            context.set_latency_samples(latency);
        }
        // Its own handle: the player's lock is held while `self` plays the rig.
        let shared = Arc::clone(&self.shared);
        let Ok(mut player) = shared.player.try_lock() else {
            silence(output, frames);
            return ProcessStatus::Normal;
        };
        let Some(player) = player.as_mut() else {
            silence(output, frames);
            return ProcessStatus::Normal;
        };
        player.meet(&before.0, before.1);
        let transport = context.transport();
        let t = BlockTransport {
            playing: transport.playing,
            pos_frame: transport.pos_samples().unwrap_or(0),
            tempo_bpm: transport.tempo,
        };
        // Claimed: the host sends only live input.
        let input = if self.shared.claimed() { Input::Live } else { Input::Track };
        if let Ok(published) = self.shared.schedule.try_lock() {
            // An `Arc` taken or let go of; the schedule itself is freed by
            // the annotator (`Shared::publish`), never here.
            if !option_ptr_eq(published.as_ref(), self.current.as_ref()) {
                self.current.clone_from(&published);
            }
        }
        let scratch = &mut self.scratch[..frames * 2];
        // The loop the host plays round (it says one only while playing):
        // the sampler has its start built during a pass, so each wrap is
        // exact.
        player.set_loop(transport.loop_range_samples().filter(|_| transport.playing));
        // The instance's live setting, when the editor changed it.
        let live = self.shared.status.live.load(Ordering::Acquire);
        if live != self.applied_live {
            let setting = crate::live::LiveSetting::unpack(live);
            player.set_live_version(setting.on, setting.over);
            self.applied_live = live;
        }
        if input == Input::Live {
            player.process(self.current.as_ref(), &t, input, &self.events, scratch);
        } else {
            // Not claimed: the host still sends the track's notes. What the
            // document plays at that frame is the track's; the rest, and
            // anything the host marks live, is live (REAPER marks nothing).
            player.process_unclaimed(self.current.as_ref(), &t, &self.events, &self.marked, scratch);
        }
        if let Ok(mut left) = shared.left.try_lock() {
            player.take_finished_voices(|voice| left.take_voice(voice));
        }
        for (i, [left, right]) in scratch.as_chunks::<2>().0.iter().enumerate() {
            output[0][i] = *left;
            output[1][i] = *right;
        }
        self.play_rig(output, frames, &t);
        ProcessStatus::Normal
    }
}

/// The finished voices each bank keeps for another thread to free: its whole
/// pool may end in one block.
const KEPT_VOICES: usize = 224;

/// How long a replayed rig fades in over the one it replaces (live).
const REPLAY_FADE_MS: u64 = 5;
/// How far ahead of the playhead a live replay is built.
const REPLAY_LEAD_MS: u64 = 150;

impl SignalClap {
    /// Effect tails at a seek to `pos`: the rig as a play-through would
    /// have it. Offline, replayed from the song's start and waited for
    /// (exact); live, replayed over the rig's tail to a frame a little
    /// ahead, coming in there.
    fn replay_at(&mut self, pos: i64, block: usize) -> bool {
        self.awaited = None;
        let saved = self
            .params
            .effect_tails
            .try_read()
            .ok()
            .and_then(|word| crate::replay::EffectTails::parse(&word));
        let tails = saved.unwrap_or_else(|| self.shared.patch_tails.try_lock().map_or(crate::replay::EffectTails::On, |t| *t));
        let (Some(worker), Some(schedule)) = (self.replay.as_ref(), self.current.as_ref()) else {
            return false;
        };
        let Some(opening) = self
            .rig
            .as_ref()
            .map(Rig::opening)
            .filter(|_| tails != crate::replay::EffectTails::Off)
        else {
            return false;
        };
        let rate = i64::from(self.shared.rate.load(Ordering::Relaxed));
        if self.offline {
            // No deadline offline: wait for the exact rig.
            if worker.ask(schedule, (&self.switches, opening), 0, pos, block) {
                let rig = loop {
                    if let Some(rig) = worker.take(pos) {
                        break rig;
                    }
                    std::thread::sleep(std::time::Duration::from_micros(200));
                };
                self.rig = Some(rig);
                return true;
            }
            return false;
        }
        let at = pos + rate * REPLAY_LEAD_MS as i64 / 1000;
        let from = at - (signal::TAIL_SECONDS * rate as f64) as i64;
        if worker.ask(schedule, (&self.switches, opening), from, at, block) {
            self.awaited = Some(at);
        }
        false
    }

    /// The sampler's output through the rig: the patch the timeline had
    /// switched to at a seek, each switch on its frame as it plays, a live
    /// program change at once.
    fn play_rig(&mut self, output: &mut [&mut [f32]], frames: usize, t: &BlockTransport) {
        let shared = Arc::clone(&self.shared);
        // A new rig from the loader, its replay thread with it (or none, for
        // a patch without one): the old go back to be freed elsewhere.
        if let Ok(mut slot) = shared.fresh.try_lock()
            && slot.is_some()
            && let Ok(mut left) = shared.left.try_lock()
            && left.has_room()
            && let Some(fresh) = slot.take()
        {
            left.rigs.extend(std::mem::replace(&mut self.rig, fresh.rig));
            left.rigs.extend(self.leaving.take().map(|(rig, _)| rig));
            if self.rig.is_none() {
                // A patch of the sampler alone has none to switch.
                self.live_program = None;
            }
            left.workers.extend(std::mem::replace(&mut self.replay, fresh.replay));
            self.chosen = self.rig.as_ref().map(Rig::opening);
            self.awaited = None;
        }
        if let Ok(published) = self.shared.switches.try_lock()
            && !Arc::ptr_eq(&published, &self.switches)
        {
            // An `Arc` taken; the old list is freed by the annotator.
            self.switches = Arc::clone(&published);
        }
        let jumped = self.next_pos != Some(t.pos_frame);
        self.next_pos = t.playing.then_some(t.pos_frame + frames as i64);
        let [left, right, ..] = output else { return };
        let (left, right) = (&mut left[..frames], &mut right[..frames]);
        // Replayed exactly (offline): the rig is where a play-through is.
        let replayed = jumped && t.playing && self.replay_at(t.pos_frame, frames);
        let Some(rig) = self.rig.as_mut() else {
            if let Some(pedal) = &mut self.live_program {
                (pedal.at, pedal.waited) = (0, true);
            }
            return;
        };
        // The editor's word, then the playing patch back to it.
        let status = &self.shared.status;
        if let Ok(asked) = usize::try_from(status.asked.swap(-1, Ordering::Relaxed)) {
            rig.choose(asked);
            self.chosen = Some(asked);
            // A rig being replayed opens on the patch before this choice.
            self.awaited = None;
        }
        status.playing.store(rig.playing(), Ordering::Relaxed);
        // The timeline's own, sent as an event too, plays from the timeline.
        let pedal = self
            .live_program
            .take()
            .filter(|pedal| !(t.playing && is_the_timelines(&self.switches, pedal.program, t.pos_frame, frames)))
            // A start inside the song: the host may say again what it's on.
            .filter(|pedal| !(t.playing && jumped && program_at(&self.switches, t.pos_frame) == Some(pedal.program)));
        // Surely the player's, not the track's sent by a host that doesn't
        // say which is which: play starts on it, and it's saved.
        let known = self.shared.claimed() || (status.version.load(Ordering::Relaxed) != 0 && self.current.is_some());
        if let Some(pedal) = pedal {
            let patch = rig.patch_of_program(pedal.program);
            if !t.playing || (known && !pedal.waited) {
                rig.open_on(patch);
                self.chosen = Some(patch);
                status.keep.store(patch as i64, Ordering::Release);
                status.dirty.store(true, Ordering::Release);
            }
            if !t.playing {
                rig.switch_in(pedal.at as usize, patch);
            }
            // A rig being replayed is on the patch before it.
            self.awaited = None;
        }
        if !t.playing {
            self.awaited = None;
            if let Some((old, fade)) = self.leaving.as_mut() {
                // Stopped inside the fade: it ends as it was going.
                hold(&mut self.held, left, right);
                let n = left.len().min(self.held[0].len());
                let [held_left, held_right] = &mut self.held;
                old.process(&mut held_left[..n], &mut held_right[..n]);
                rig.process(&mut left[..n], &mut right[..n]);
                *fade = under(*fade, fade_frames(&shared), &mut left[..n], &mut right[..n], &self.held);
                self.free_left(&shared);
            } else {
                rig.process(left, right);
            }
            return;
        }
        if jumped && !replayed {
            rig.place_at(t.pos_frame, &self.switches);
        }
        // After the timeline's place: one held till the rig came is the
        // player's word still.
        if let Some(pedal) = pedal {
            rig.switch_in(pedal.at as usize, rig.patch_of_program(pedal.program));
            self.awaited = None;
        }
        // A replayed rig due in this block: the stretch before it on the
        // rig playing, the rest on the new one, the old fading out under it.
        let due = self.awaited.filter(|at| (t.pos_frame..t.pos_frame + frames as i64).contains(at));
        let split = due.map_or(frames, |at| (at - t.pos_frame) as usize);
        rig.play(&mut left[..split], &mut right[..split], t.pos_frame, &self.switches);
        if let Some(at) = due {
            self.awaited = None;
            // One leaving at a time: another would have to be freed here.
            if self.leaving.is_none()
                && let Some(new) = self.replay.as_ref().and_then(|worker| worker.take(at))
            {
                if let Some(old) = self.rig.replace(new) {
                    self.leaving = Some((old, fade_frames(&shared)));
                }
            }
        }
        let rest = (split..frames, t.pos_frame + split as i64);
        if rest.0.is_empty() {
            return;
        }
        let Some(rig) = self.rig.as_mut() else { return };
        let (from, pos) = rest;
        if let Some((old, fade)) = self.leaving.as_mut() {
            // The leaving rig on its own copy of the input, fading out.
            let (left, right) = (&mut left[from.clone()], &mut right[from]);
            hold(&mut self.held, left, right);
            let n = left.len().min(self.held[0].len());
            let [held_left, held_right] = &mut self.held;
            old.play(&mut held_left[..n], &mut held_right[..n], pos, &self.switches);
            rig.play(&mut left[..n], &mut right[..n], pos, &self.switches);
            *fade = under(*fade, fade_frames(&shared), &mut left[..n], &mut right[..n], &self.held);
            self.free_left(&shared);
        } else {
            rig.play(&mut left[from.clone()], &mut right[from], pos, &self.switches);
        }
    }
}

impl SignalClap {
    /// The leaving rig, faded out, to be freed by another thread; kept a
    /// block longer when that one is at it this very moment.
    fn free_left(&mut self, shared: &Shared) {
        if self.leaving.as_ref().is_some_and(|(_, fade)| *fade == 0)
            && let Some((old, _)) = self.leaving.take()
        {
            self.leaving = crate::replay::Left::take(&shared.left, old).map(|old| (old, 0));
        }
    }
}

/// How long a replayed rig fades in, in frames.
fn fade_frames(shared: &Shared) -> usize {
    ((u64::from(shared.rate.load(Ordering::Relaxed)) * REPLAY_FADE_MS / 1000) as usize).max(1)
}

/// A copy of the block's input into `held`, as much as it holds.
fn hold(held: &mut [Vec<f32>; 2], left: &[f32], right: &[f32]) {
    for (held, sound) in held.iter_mut().zip([left, right]) {
        let n = sound.len().min(held.len());
        held[..n].copy_from_slice(&sound[..n]);
    }
}

/// `held` fading out under `left` and `right`, `fade` frames of its `total`
/// left; what's left after it.
fn under(fade: usize, total: usize, left: &mut [f32], right: &mut [f32], held: &[Vec<f32>; 2]) -> usize {
    for (sound, held) in [&mut *left, right].into_iter().zip(held) {
        for (i, (sound, held)) in sound.iter_mut().zip(held).enumerate() {
            let out = fade.saturating_sub(i) as f32 / total.max(1) as f32;
            *sound = *sound * (1.0 - out) + held * out;
        }
    }
    fade.saturating_sub(left.len())
}

/// Whether `program`, sent as an event in the block of `frames` from `pos`, is
/// one the timeline switches to there (a frame or two off, as hosts round).
fn is_the_timelines(switches: &[(i64, u8)], program: u8, pos: i64, frames: usize) -> bool {
    let first = switches.partition_point(|(at, _)| *at < pos - 2);
    switches[first..]
        .iter()
        .take_while(|(at, _)| *at <= pos + frames as i64 + 2)
        .any(|(_, its)| *its == program)
}

/// Whether the host's transport plays.
fn t_playing(context: &mut impl ProcessContext<SignalClap>) -> bool {
    context.transport().playing
}

/// The block's notes and CCs as the player takes them, in order; the last
/// program change played live, if one was.
/// The block's events into `out`, and those the host marked live
/// (`CLAP_EVENT_IS_LIVE`) into `marked` too; the last program change and its
/// frame.
pub(crate) fn collect_events(
    context: &mut impl ProcessContext<SignalClap>,
    out: &mut Vec<(u32, LiveEvent)>,
    marked: &mut Vec<(u32, LiveEvent)>,
    frames: usize,
) -> Option<(u32, u8)> {
    out.clear();
    marked.clear();
    let mut program = None;
    let last = frames.saturating_sub(1) as u32;
    while let Some((event, is_live)) = context.next_event_with_live() {
        let at = event.timing().min(last);
        let live = match event {
            // A wildcard key (CLAP allows one) names no single note: skipped.
            NoteEvent::NoteOn { key, velocity, .. } => key.number().map(|note| LiveEvent::NoteOn {
                note,
                velocity: (velocity * 127.0).round().clamp(1.0, 127.0) as u8,
            }),
            NoteEvent::NoteOff { key, .. } => key.number().map(|note| LiveEvent::NoteOff { note }),
            NoteEvent::MidiCC { cc, value, .. } => Some(LiveEvent::Cc {
                cc,
                value: (value * 127.0).round().clamp(0.0, 127.0) as u8,
            }),
            NoteEvent::MidiPitchBend { value, .. } => Some(LiveEvent::Bend {
                raw: (value * 16_384.0).round().clamp(0.0, 16_383.0) as u16,
            }),
            NoteEvent::MidiProgramChange { program: p, .. } => {
                program = Some((at, p));
                None
            }
            _ => None,
        };
        if let Some(live) = live
            && out.len() < out.capacity()
        {
            out.push((at, live));
            if is_live && marked.len() < marked.capacity() {
                marked.push((at, live));
            }
        }
    }
    program
}

fn init_logging() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Hosts swallow stderr: a file beside the temp folder's.
        let Ok(file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("signal-clap.log"))
        else {
            return;
        };
        let filter = tracing_subscriber::EnvFilter::try_from_default_env()
            .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("signal_clap=info,warn"));
        // A host that set a subscriber already keeps its own.
        let _ = tracing_subscriber::fmt()
            .with_env_filter(filter)
            .with_writer(Mutex::new(file))
            .with_ansi(false)
            .try_init();
    });
}

impl ClapPlugin for SignalClap {
    const CLAP_ID: &'static str = "com.fasttrackstudio.signal";
    const CLAP_DESCRIPTION: Option<&'static str> =
        Some("Signal: the sampler playing its track's timeline ahead of the transport, so every transition lands on the grid");
    const CLAP_MANUAL_URL: Option<&'static str> = None;
    const CLAP_SUPPORT_URL: Option<&'static str> = None;
    const CLAP_FEATURES: &'static [ClapFeature] = &[ClapFeature::Instrument, ClapFeature::Sampler, ClapFeature::Stereo];

    fn clap_extension(id: &std::ffi::CStr) -> Option<*const std::ffi::c_void> {
        // Version 2's half is version 1's: the same vtable for either id.
        (id == FTS_EXT_TIMELINE_NOTES || id == FTS_EXT_TIMELINE_NOTES_2).then(PluginTimelineNotesVtable::<crate::timeline::Lookup>::as_ptr)
    }

    fn extension_state(&self) -> Option<Arc<dyn std::any::Any + Send + Sync>> {
        Some(self.shared.clone())
    }

    fn clap_init(state: &Arc<dyn std::any::Any + Send + Sync>, _plugin: *const clap_plugin, host: *const clap_host) {
        if let Ok(shared) = Arc::clone(state).downcast::<Shared>() {
            shared.host.store(host.cast_mut(), Ordering::Release);
        }
    }
}
