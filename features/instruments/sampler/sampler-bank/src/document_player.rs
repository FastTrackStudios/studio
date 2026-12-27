//! Document playback in a host: the track's [`Schedule`] played ahead of
//! the transport, live input played beside it, seeks reconstructed off the
//! audio thread.
//!
//! A [`DocumentPlayer`] owns up to three banks of ONE patch, sharing one
//! sample cache (`PlayerPatch::shared_cache`), so the second and third
//! cost voices, not samples:
//!
//! - the **document** bank, walked by a [`RealtimeScheduler`]: every note
//!   of the document fired at its frame, legato transitions and shorts
//!   pre-fired by their leads, so each is heard on its grid tick;
//! - the **live** bank: what arrives as MIDI while the document plays. A
//!   live note has no future, so it can't be pre-fired: it plays the
//!   strict-live way (reactive legato, the low-latency curve), as the
//!   offline `render_live_replay` replays a part. Its output is summed
//!   with the document's, and it never touches the document bank, so
//!   playing over a track leaves the track's playback exact;
//! - the **shadow** bank, on a worker thread: where a seek's
//!   reconstruction runs ([`reconstruct_at`]) when replaying the activity
//!   span inline would stall the audio thread ([`SeekPolicy`]).
//!
//! ## Which input is live
//!
//! [`Input::Live`]: the host claimed the track's playback for the plugin
//! (`host-timeline/1`'s `set_playback_claimed`), so every event that
//! arrives is live — it plays on the live bank. [`Input::Track`]: the host
//! still sends the track's own notes, which the document already plays —
//! they are dropped while the document plays (phase 2's rule). With the
//! transport stopped or no document, events play on the document bank as
//! a plain live instrument.
//!
//! ## Seeks
//!
//! A discontinuity whose replay is short ([`SeekPolicy::inline_max_frames`])
//! reconstructs inline at the seek block, bit-exactly: the first frame out
//! is the full render's. A longer one is handed to the worker, which
//! reconstructs the shadow bank at `P + lead`; until the playhead gets
//! there the document is silent, then the shadow bank is swapped in (the
//! few frames between where it was built and the block are caught up on
//! the audio thread) behind a [`SeekPolicy::fade_frames`] fade-in. From
//! the end of the fade on, the output is the full render's again, bit for
//! bit. A host pre-roll at least `lead` long hides the gap entirely.
//! Offline renders use [`SeekPolicy::EXACT`] (always inline).
//!
//! A start from a stopped transport needs no gap: the stopped blocks say
//! where play will start, so the worker builds the bank there while the
//! transport waits (a **cue**). When the first playing block starts on
//! the cued frame and the cue is ready, it's swapped in with no fade: the
//! output is the full render from the first frame. (A cue not ready yet
//! comes in as a seek's does.) A loop is cued the same way: told the loop
//! ([`DocumentPlayer::set_loop`]), the player has its start built while a
//! pass plays, and every wrap is the full render from the loop's start.
//!
//! ## Realtime
//!
//! [`process`](DocumentPlayer::process) allocates nothing, takes no lock
//! that can wait (`try_lock` only, on the worker's hand-over slots) and
//! does no I/O; banks move between threads as boxes, never dropped on the
//! audio thread. The worker is woken with `Thread::unpark`.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use crate::bank::SamplerBank;
use crate::document::{MarkerKind, Schedule};
use crate::document_rt::{BlockTransport, RealtimeScheduler, Reconstructed, WARM_CHUNK, reconstruct_at};

/// One live MIDI event, at a frame of the block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveEvent {
    NoteOn {
        note: u8,
        velocity: u8,
    },
    NoteOff {
        note: u8,
    },
    Cc {
        cc: u8,
        value: u8,
    },
    /// The pitch wheel: 0 to 16 383, 8 192 at rest.
    Bend {
        raw: u16,
    },
}

/// What the events handed to [`DocumentPlayer::process`] are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Input {
    /// The host claimed the track's playback: every event is live.
    Live,
    /// The host still plays the track's own notes as events.
    Track,
}

/// When a seek reconstructs inline, and how the deferred one comes in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SeekPolicy {
    /// Replays up to this long (frames of audio replayed) run inline at
    /// the seek block, bit-exact from its first frame.
    pub inline_max_frames: u64,
    /// A deferred reconstruction is built for the playhead this far ahead.
    pub lead_frames: u64,
    /// At most this many frames are caught up on the audio thread when the
    /// shadow bank comes back late; beyond, it is built again further on.
    pub catch_up_max: u64,
    /// The fade-in after a deferred reconstruction comes in.
    pub fade_frames: u32,
}

impl SeekPolicy {
    /// Always inline: every start bit-exact (offline renders, tests).
    pub const EXACT: Self = Self {
        inline_max_frames: u64::MAX,
        lead_frames: 0,
        catch_up_max: 0,
        fade_frames: 0,
    };

    /// For a live host at `sample_rate`: replays of up to 50 ms of audio
    /// inline (a few ms of work, see `examples/seek_cost.rs`), otherwise
    /// built 150 ms ahead, a 5 ms fade-in.
    #[must_use]
    pub fn live(sample_rate: u32) -> Self {
        let ms = |n: u64| u64::from(sample_rate) * n / 1000;
        Self {
            inline_max_frames: ms(50),
            lead_frames: ms(150),
            catch_up_max: ms(40),
            fade_frames: u32::try_from(ms(5)).unwrap_or(240),
        }
    }
}

/// What a block of [`DocumentPlayer::process`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Played {
    /// No document playing: the events played on the document bank, live.
    Live,
    /// The document played (and live input beside it, or dropped).
    Document,
    /// The document is being reconstructed off-thread: silent until it
    /// comes in (live input still plays).
    Reconstructing,
}

type Done = (Box<SamplerBank>, Arc<Schedule>, Reconstructed);

/// The hand-over between the audio thread and the worker. The audio
/// thread only `try_lock`s.
struct Exchange {
    id: String,
    request: Mutex<Option<(Arc<Schedule>, i64)>>,
    idle: Mutex<Option<Box<SamplerBank>>>,
    done: Mutex<Option<Done>>,
    quit: AtomicBool,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Exchange {
    /// The worker's loop: reconstruct each request on the idle bank and
    /// hand it back.
    fn run(&self) {
        let mut scratch = vec![0.0f32; WARM_CHUNK * 2];
        while !self.quit.load(Ordering::Acquire) {
            let Some((sched, at)) = lock(&self.request).take() else {
                std::thread::park();
                continue;
            };
            let Some(mut bank) = lock(&self.idle).take() else {
                // Its bank is still out: try again when woken.
                lock(&self.request).get_or_insert((sched, at));
                std::thread::park();
                continue;
            };
            let done = reconstruct_at(&mut bank, &self.id, &sched, at, &mut scratch);
            *lock(&self.done) = Some((bank, sched, done));
        }
    }
}

struct Worker {
    exchange: Arc<Exchange>,
    thread: std::thread::Thread,
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.exchange.quit.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

/// What a deferred reconstruction is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Why {
    /// A seek: the document is silent until it comes in.
    Seek,
    /// A new schedule (an edit) while playing: the old one plays on until
    /// the new one comes in at the same frame.
    Edit,
    /// Where a stopped transport will start: built at that frame, swapped
    /// in at the first playing block with no fade.
    Cue,
}

/// A deferred reconstruction in flight.
#[derive(Debug, Clone, Copy)]
struct Pending {
    /// The frame it is built for.
    at: i64,
    /// Where the next block must start for the transport to be playing on.
    next: i64,
    why: Why,
}

/// Document playback, live input and seeks for one bank instrument. See
/// the module docs.
pub struct DocumentPlayer {
    id: String,
    doc: Box<SamplerBank>,
    live: Option<Box<SamplerBank>>,
    scheduler: RealtimeScheduler,
    adopted: Option<Arc<Schedule>>,
    /// Keys played live and still held ([`process_unclaimed`](Self::process_unclaimed)):
    /// their note-offs are live too.
    live_keys: [bool; 128],
    /// Keys the live bank holds: let go of after the timeline stopped, the
    /// note-off is theirs.
    live_held: [bool; 128],
    /// Where the pitch wheel was last put, 8192 at rest.
    wheel: u16,
    /// Where the controllers were last put live ([`UNMOVED`]: never).
    controllers: [u8; 120],
    /// The document's bank plays live and knows them: not once the timeline
    /// has played on it.
    knows: bool,
    /// The host's controllers have been told ([`meet`](Self::meet)).
    met: bool,
    /// The block's live events, worked out in place (never grows past its
    /// capacity on the audio thread).
    live_events: Vec<(u32, LiveEvent)>,
    worker: Option<Worker>,
    /// A bank back from the worker or swapped out, waiting to go back.
    spare: Option<Box<SamplerBank>>,
    pending: Option<Pending>,
    /// A schedule published while playing, built on the worker before it
    /// takes over ([`Why::Edit`]).
    incoming: Option<Arc<Schedule>>,
    policy: SeekPolicy,
    /// Frames of fade-in left, and its length.
    fade: (u32, u32),
    /// The loop the transport plays round (frames, end exclusive).
    looping: Option<(i64, i64)>,
    /// The loop's start, asked of the worker while a pass plays.
    loop_cue: Option<i64>,
    /// The instance's word on the live version, once it has given one
    /// ([`set_live_version`](Self::set_live_version)): on, and its override.
    live_version: Option<(bool, sampler_dsp::LiveOverride)>,
    /// The host renders offline: banks decode a missing sample in place.
    offline: bool,
    live_scratch: Vec<f32>,
}

/// The pitch wheel let go of.
const WHEEL_AT_REST: u16 = 8192;

/// The mode message that puts the controllers back.
pub const RESET_ALL_CONTROLLERS: u8 = 121;

/// In a list of controllers' values, one nobody moved.
pub const UNMOVED: u8 = 0xff;

/// Where [`RESET_ALL_CONTROLLERS`] puts the controllers that were moved: the
/// pedals up, expression open. The dynamics (1) and the vibrato (2) stay, as
/// the sampler has them.
pub fn reset(controllers: &mut [u8; 120]) {
    for (cc, rest) in [(64, 0), (65, 0), (66, 0), (67, 0), (11, 127)] {
        if controllers[cc] != UNMOVED {
            controllers[cc] = rest;
        }
    }
}

/// The controllers' values to tell a bank that comes later, in the order it
/// takes them: the dynamics (1) last, as what it picks is of the articulation
/// the others picked; never 59, which starts the round robins over.
pub fn told(controllers: &[u8; 120]) -> impl Iterator<Item = (u8, u8)> + '_ {
    let at = |cc: u8| (cc, controllers[usize::from(cc)]);
    let rest = (0..120).filter(|cc| ![1, 59].contains(cc));
    rest.chain([1]).map(at).filter(|(_, value)| *value != UNMOVED)
}

impl DocumentPlayer {
    /// A player for instrument `id` of `doc` (and `live`, the same patch
    /// on a bank of its own; `None`: live input is dropped while the
    /// document plays). `max_block` sizes the live scratch.
    #[must_use]
    pub fn new(id: impl Into<String>, doc: SamplerBank, live: Option<SamplerBank>, max_block: usize) -> Self {
        let id = id.into();
        Self {
            scheduler: RealtimeScheduler::new(id.clone()),
            id,
            doc: Box::new(doc),
            live: live.map(Box::new),
            adopted: None,
            live_keys: [false; 128],
            live_held: [false; 128],
            wheel: WHEEL_AT_REST,
            controllers: [UNMOVED; 120],
            knows: false,
            met: false,
            live_events: Vec::with_capacity(LIVE_EVENTS),
            worker: None,
            spare: None,
            pending: None,
            incoming: None,
            policy: SeekPolicy::EXACT,
            fade: (0, 0),
            looping: None,
            live_version: None,
            offline: false,
            loop_cue: None,
            live_scratch: vec![0.0; max_block.max(1) * 2],
        }
    }

    /// Reconstruct long seeks on `shadow` (the same patch, a bank of its
    /// own) on a worker thread, as `policy` says.
    ///
    /// # Errors
    ///
    /// When the worker thread can't be started.
    pub fn with_worker(mut self, shadow: SamplerBank, policy: SeekPolicy) -> std::io::Result<Self> {
        let exchange = Arc::new(Exchange {
            id: self.id.clone(),
            request: Mutex::new(None),
            idle: Mutex::new(Some(Box::new(shadow))),
            done: Mutex::new(None),
            quit: AtomicBool::new(false),
        });
        // Each lock taken once here, off the audio thread: where std's mutex
        // is a pthread one (macOS), it's made on its first lock, and the
        // audio thread's `try_lock` would otherwise be the first (an
        // allocation, when it beats the worker to it).
        drop(lock(&exchange.request));
        drop(lock(&exchange.idle));
        drop(lock(&exchange.done));
        let run = Arc::clone(&exchange);
        let join = std::thread::Builder::new()
            .name("signal-sampler-reconstruct".into())
            .spawn(move || run.run())?;
        self.worker = Some(Worker {
            exchange,
            thread: join.thread().clone(),
        });
        self.policy = policy;
        Ok(self)
    }

    /// Live input plays the patch's live version (`LiveSpec`) on both
    /// banks: what arrives with no future is quick and zero-latency, the
    /// timeline keeps the full playback version. Without it, live input
    /// plays the historical reactive legato.
    #[must_use]
    pub fn with_live_version(mut self) -> Self {
        self.doc.set_live_profile(&self.id, true);
        if let Some(live) = self.live.as_deref_mut() {
            live.set_live_profile(&self.id, true);
        }
        self
    }

    /// The document bank (offline tools, tests).
    #[must_use]
    pub fn document_bank(&self) -> &SamplerBank {
        &self.doc
    }

    /// The scheduler (its counters, for tests and reports).
    #[must_use]
    pub fn scheduler(&self) -> &RealtimeScheduler {
        &self.scheduler
    }

    /// The loop the transport plays round, in frames (end exclusive), or
    /// `None`: each block's, before [`process`](Self::process). While a
    /// pass plays the loop's start is built on the worker, so the wrap is
    /// exact.
    pub fn set_loop(&mut self, looping: Option<(i64, i64)>) {
        self.looping = looping.filter(|(start, end)| start < end);
    }

    /// How live input plays: on the patch's live version (`on`, with the
    /// instance's `over` its fields), or the historical reactive path. The
    /// live bank takes it now, the document's as it plays live input (no
    /// timeline playing); the timeline's own notes never play live. On the
    /// audio thread, allocating nothing.
    /// Offline (the host renders with no deadline): every bank decodes a
    /// sample a note needs that isn't resident yet, rather than drop the
    /// note while it warms. Applied to whichever bank plays, at each block.
    pub fn set_offline(&mut self, offline: bool) {
        self.offline = offline;
    }

    pub fn set_live_version(&mut self, on: bool, over: sampler_dsp::LiveOverride) {
        self.live_version = Some((on, over));
        if let Some(live) = self.live.as_deref_mut() {
            live.set_live_profile(&self.id, on);
            live.set_live_override(&self.id, over);
        }
    }

    /// Whether the start from where the stopped playhead stands has been
    /// built (a cue), or needs none (its replay runs inline): Play will
    /// be the full render from its first frame.
    #[must_use]
    pub fn cued(&self) -> bool {
        match (self.pending, &self.worker) {
            (Some(p), Some(worker)) if p.why == Why::Cue => worker
                .exchange
                .done
                .try_lock()
                .is_ok_and(|done| done.as_ref().is_some_and(|d| d.2.at == p.at)),
            _ => self.adopted.is_some(),
        }
    }

    /// Whether the start of the loop playing has been built: its wrap will
    /// be the full render from its first frame.
    #[cfg(test)]
    pub(crate) fn loop_cued(&self) -> bool {
        let (Some(start), Some(worker)) = (self.loop_cue, &self.worker) else {
            return false;
        };
        worker
            .exchange
            .done
            .try_lock()
            .is_ok_and(|done| done.as_ref().is_some_and(|d| d.2.at == start))
    }

    /// Where the controllers (by number, [`UNMOVED`] for one nobody moved) and
    /// the wheel were before this player came: a patch loaded under a held
    /// pedal knows it's down. The first call counts, the rest do nothing.
    pub fn meet(&mut self, controllers: &[u8; 120], wheel: u16) {
        if std::mem::replace(&mut self.met, true) {
            return;
        }
        self.controllers = *controllers;
        self.wheel = wheel;
        if let Some(live) = self.live.as_deref_mut() {
            for (cc, value) in told(controllers) {
                live.told_cc(&self.id, cc, value);
            }
            live.pitch_bend(&self.id, wheel);
        }
    }

    /// A controller moved live. A mode message (all notes off…) is no
    /// controller.
    fn moved(&mut self, cc: u8, value: u8) {
        if cc == RESET_ALL_CONTROLLERS {
            reset(&mut self.controllers);
            return;
        }
        if let Some(at) = self.controllers.get_mut(usize::from(cc)) {
            *at = value;
        }
    }

    /// Hand the voices that finished since the last call to `give`, to be
    /// freed on another thread
    /// ([`SamplerBank::keep_finished_voices`]). Real-time safe.
    pub fn take_finished_voices(&mut self, mut give: impl FnMut(sampler_dsp::engine::voice::Voice)) {
        self.doc.take_finished_voices(&mut give);
        if let Some(live) = self.live.as_deref_mut() {
            live.take_finished_voices(&mut give);
        }
    }

    /// The voices the document's bank and the live one sound.
    #[cfg(test)]
    pub(crate) fn sounding(&self) -> (usize, usize) {
        let live = self.live.as_deref().map_or(0, |bank| bank.active_voices(&self.id));
        (self.doc.active_voices(&self.id), live)
    }

    /// One block. `published` is the schedule to play (adopted here, at
    /// the block boundary, when it changed); `events` are this block's
    /// MIDI at their frames, sorted; `out` is interleaved stereo, written.
    pub fn process(
        &mut self,
        published: Option<&Arc<Schedule>>,
        t: &BlockTransport,
        input: Input,
        events: &[(u32, LiveEvent)],
        out: &mut [f32],
    ) -> Played {
        let live = match input {
            Input::Live => events,
            Input::Track => &[],
        };
        self.process_marked(published, t, events, live, out)
    }

    /// [`process`](Self::process) for a host that never handed the plug-in
    /// its playback and may not mark live events either (REAPER sets no
    /// `CLAP_EVENT_IS_LIVE`): it sends the track's own notes beside what's
    /// played live. While the document plays, an event is the track's when
    /// the document plays the same thing at that frame (a note-on with a
    /// note of that key arriving there, a note-off with a note of that key
    /// ending there, a controller with that controller there, within
    /// [`SAME_FRAME`]); anything else is live: a note-on, and the note-off
    /// of a key held live. Events in `marked` (the host's own mark) are
    /// live whatever they match. Otherwise every event plays.
    pub fn process_unclaimed(
        &mut self,
        published: Option<&Arc<Schedule>>,
        t: &BlockTransport,
        events: &[(u32, LiveEvent)],
        marked: &[(u32, LiveEvent)],
        out: &mut [f32],
    ) -> Played {
        let mut live = std::mem::take(&mut self.live_events);
        live.clear();
        if let Some(schedule) = published.filter(|_| t.playing) {
            for &(at, event) in events {
                let frame = t.pos_frame + i64::from(at);
                let is_live = marked.contains(&(at, event))
                    || match event {
                        LiveEvent::NoteOn { note, .. } => {
                            let played = !schedule_has(schedule, frame, |m| m.kind == MarkerKind::Arrival && m.note == note);
                            if played {
                                self.live_keys[usize::from(note & 127)] = true;
                            }
                            played
                        }
                        // The document's own note-off (a track note ending
                        // there) is the track's; another, of a key held live,
                        // is live.
                        LiveEvent::NoteOff { note } => {
                            !schedule_ends(schedule, frame, note) && std::mem::take(&mut self.live_keys[usize::from(note & 127)])
                        }
                        LiveEvent::Cc { cc, .. } => !schedule_has_cc(schedule, frame, cc),
                        // The document has no wheel: it's the player's.
                        LiveEvent::Bend { .. } => true,
                    };
                if is_live && live.len() < live.capacity() {
                    live.push((at, event));
                }
            }
        }
        let played = self.process_marked(published, t, events, &live, out);
        self.live_events = live;
        played
    }

    /// [`process`](Self::process) for a host that marks each live event
    /// itself (CLAP's `CLAP_EVENT_IS_LIVE`) without having handed the
    /// plug-in its playback: `events` are all of the block's MIDI, `live`
    /// the ones marked live (sorted too). While the document plays, only
    /// `live` play, on the live bank: the rest are the track's own notes,
    /// which the document already plays. Otherwise every event plays.
    pub fn process_marked(
        &mut self,
        published: Option<&Arc<Schedule>>,
        t: &BlockTransport,
        events: &[(u32, LiveEvent)],
        live: &[(u32, LiveEvent)],
        out: &mut [f32],
    ) -> Played {
        let frames = out.len() / 2;
        let _reads = self.offline.then(crate::offline_reads);
        if self.offline {
            // A bank the worker built doesn't know: told each block.
            self.doc.set_decode_on_miss(&self.id, true);
            if let Some(live) = self.live.as_deref_mut() {
                live.set_decode_on_miss(&self.id, true);
            }
        }
        self.return_spare();
        self.adopt_schedule(published, t);
        let want = t.playing && self.adopted.is_some();
        if !t.playing {
            self.cue(t);
        } else if !want {
            self.pending = None;
        }
        if want {
            self.take_edit(t);
        }
        if want {
            self.cue_loop(t);
        } else {
            self.loop_cue = None;
        }
        // The wheel is the player's: the timeline's bank plays as written
        // while it plays, and where the wheel is once it's played live.
        // Told each block, as the worker may have changed the bank.
        self.doc.pitch_bend(&self.id, if want { WHEEL_AT_REST } else { self.wheel });
        for (_, event) in if want { live } else { events } {
            match *event {
                LiveEvent::Bend { raw } => self.wheel = raw,
                LiveEvent::Cc { cc, value } => {
                    if cc == RESET_ALL_CONTROLLERS {
                        self.wheel = WHEEL_AT_REST;
                    }
                    if want {
                        self.moved(cc, value);
                    }
                }
                _ => {}
            }
        }
        self.knows &= !want;
        let played = if want && self.deferring(t, frames) {
            out.fill(0.0);
            Played::Reconstructing
        } else if self.scheduler.process_block(&mut self.doc, t, out) {
            self.apply_fade(out);
            Played::Document
        } else {
            // The document's bank plays what comes live while no timeline
            // does; it may be one the worker built, so it's told the
            // instance's live version here, where it plays live.
            if let Some((on, over)) = self.live_version {
                self.doc.set_live_profile(&self.id, on);
                self.doc.set_live_override(&self.id, over);
            }
            if !std::mem::replace(&mut self.knows, true) {
                for (cc, value) in told(&self.controllers) {
                    self.doc.told_cc(&self.id, cc, value);
                }
            }
            for (_, event) in events {
                if let LiveEvent::Cc { cc, value } = *event {
                    self.moved(cc, value);
                }
            }
            play_live(&mut self.doc, &self.id, events.iter().copied(), out);
            Played::Live
        };
        if played != Played::Live {
            self.add_live(live, out);
        } else if let Some(bank) = self.live.as_deref_mut() {
            // Its tails ring on, and it hears the keys it holds let go, and
            // where the pedal and the controllers are.
            let held = &mut self.live_held;
            let its = events.iter().copied().filter(|(_, event)| match *event {
                LiveEvent::NoteOn { .. } => false,
                LiveEvent::NoteOff { note } => std::mem::take(&mut held[usize::from(note & 127)]),
                LiveEvent::Cc { .. } | LiveEvent::Bend { .. } => true,
            });
            add_rendered(bank, its, &self.id, &mut self.live_scratch, out);
        }
        played
    }

    /// A newly published schedule: adopted at once, or — while the
    /// document plays on and its replay would be long — built on the
    /// worker for a frame ahead, the old schedule playing until then.
    fn adopt_schedule(&mut self, published: Option<&Arc<Schedule>>, t: &BlockTransport) {
        let is = |a: Option<&Arc<Schedule>>| match (a, published) {
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            (None, None) => true,
            _ => false,
        };
        if is(self.adopted.as_ref()) {
            if self.incoming.take().is_some() {
                self.pending = None;
            }
            return;
        }
        if self.incoming.is_some() && is(self.incoming.as_ref()) {
            return; // being built
        }
        let playing_on =
            t.playing && self.pending.is_none() && self.scheduler.document_active() && self.scheduler.expected_frame() == Some(t.pos_frame);
        if let (true, Some(new), Some(_)) = (playing_on, published, &self.worker) {
            let pos = t.pos_frame.max(0) as u64;
            if pos - new.reconstruction_start(pos) > self.policy.inline_max_frames {
                self.incoming = Some(Arc::clone(new));
                self.request(Arc::clone(new), t.pos_frame, Why::Edit);
                return;
            }
        }
        self.incoming = None;
        self.adopted = published.cloned();
        self.scheduler.set_schedule(self.adopted.clone());
        self.pending = None;
    }

    /// The edit's bank, if it came in for this block: the new schedule
    /// takes over here. A jump of the transport meanwhile adopts it as a
    /// seek instead.
    fn take_edit(&mut self, t: &BlockTransport) {
        let Some(p) = self.pending.filter(|p| p.why == Why::Edit) else {
            return;
        };
        let Some(new) = self.incoming.clone() else {
            return;
        };
        if self.scheduler.expected_frame() != Some(t.pos_frame) {
            self.incoming = None;
            self.pending = None;
            self.adopted = Some(Arc::clone(&new));
            self.scheduler.set_schedule(Some(new));
            return;
        }
        if t.pos_frame < p.at {
            return;
        }
        if let Some((bank, sched, done)) = self.take_done(&new, p.at) {
            if t.pos_frame.saturating_sub(p.at) as u64 > self.policy.catch_up_max {
                self.spare = Some(bank);
                self.request(new, t.pos_frame, Why::Edit);
                return;
            }
            let mut bank = bank;
            std::mem::swap(&mut self.doc, &mut bank);
            self.scheduler.set_schedule(Some(Arc::clone(&sched)));
            if self.scheduler.adopt(&mut self.doc, &done, &sched, t.pos_frame) {
                self.adopted = Some(sched);
                self.incoming = None;
                self.pending = None;
            } else {
                // Not ours after all: back to the old schedule, seeking.
                std::mem::swap(&mut self.doc, &mut bank);
                self.scheduler.set_schedule(self.adopted.clone());
            }
            self.spare = Some(bank);
        }
    }

    /// The worker's bank if it was built for `sched` at `at` (any other
    /// goes back as a spare).
    fn take_done(&mut self, sched: &Arc<Schedule>, at: i64) -> Option<Done> {
        let worker = self.worker.as_ref()?;
        let done = worker.exchange.done.try_lock().ok()?.take()?;
        if done.2.at == at && Arc::ptr_eq(&done.1, sched) {
            Some(done)
        } else {
            self.spare = Some(done.0);
            None
        }
    }

    /// Whether the document is (still) waiting for a reconstruction: a new
    /// discontinuity is handed to the worker, a finished one swapped in.
    fn deferring(&mut self, t: &BlockTransport, frames: usize) -> bool {
        if self.worker.is_none() {
            return false;
        }
        if self.pending.is_some_and(|p| p.why == Why::Edit) {
            return false; // the old schedule plays on
        }
        // The wrap of a loop whose start was asked for: taken as a cue.
        if self.pending.is_none() && self.loop_cue == Some(t.pos_frame) {
            self.loop_cue = None;
            self.pending = Some(Pending {
                at: t.pos_frame,
                next: t.pos_frame,
                why: Why::Cue,
            });
        }
        if let Some(p) = self.pending.filter(|p| p.why == Why::Cue) {
            if p.next == t.pos_frame && self.scheduler.would_relocate(t) {
                // Play, where it was cued: silent until it's swapped in.
                self.scheduler.hold(&mut self.doc);
            } else {
                self.pending = None;
            }
        }
        let jumped = self.pending.is_some_and(|p| p.next != t.pos_frame);
        if self.pending.is_none() || jumped {
            if !self.scheduler.would_relocate(t) || self.scheduler.replay_frames(t.pos_frame) <= self.policy.inline_max_frames {
                self.pending = None;
                return false;
            }
            self.scheduler.hold(&mut self.doc);
            if let Some(sched) = self.adopted.clone() {
                self.request(sched, t.pos_frame, Why::Seek);
            }
        }
        if self.try_adopt(t.pos_frame) {
            return false;
        }
        if let Some(p) = self.pending.as_mut() {
            p.next = t.pos_frame + frames as i64;
        }
        true
    }

    /// Ask the worker for `sched`'s bank at `pos + lead`.
    fn request(&mut self, sched: Arc<Schedule>, pos: i64, why: Why) {
        let at = pos + i64::try_from(self.policy.lead_frames).unwrap_or(i64::MAX / 2);
        self.request_at(sched, at, pos, why);
    }

    /// Ask the worker for `sched`'s bank at `at`, the next block at `next`.
    fn request_at(&mut self, sched: Arc<Schedule>, at: i64, next: i64, why: Why) {
        let Some(worker) = &self.worker else {
            return;
        };
        if let Ok(mut slot) = worker.exchange.request.try_lock() {
            *slot = Some((sched, at));
        }
        worker.thread.unpark();
        self.pending = Some(Pending { at, next, why });
    }

    /// Stopped: have the start from the stopped playhead built, when its
    /// replay is too long to run inline at Play.
    fn cue(&mut self, t: &BlockTransport) {
        let Some(sched) = self.adopted.clone().filter(|_| self.worker.is_some()) else {
            self.pending = None;
            return;
        };
        if self.scheduler.replay_frames(t.pos_frame) <= self.policy.inline_max_frames {
            self.pending = None;
            return;
        }
        self.recycle_stale(&sched, t.pos_frame);
        if self.pending.is_some_and(|p| p.why == Why::Cue && p.at == t.pos_frame) {
            return;
        }
        self.request_at(sched, t.pos_frame, t.pos_frame, Why::Cue);
    }

    /// While a pass of a loop plays on: have the loop's start built, when
    /// its replay is too long to run inline at the wrap.
    fn cue_loop(&mut self, t: &BlockTransport) {
        let Some((start, end)) = self.looping else {
            self.loop_cue = None;
            return;
        };
        if self.pending.is_some() || self.incoming.is_some() || t.pos_frame == start || !(start..end).contains(&t.pos_frame) {
            return;
        }
        if self.loop_cue == Some(start) {
            return;
        }
        let (Some(sched), Some(_)) = (self.adopted.clone(), &self.worker) else {
            return;
        };
        if self.scheduler.replay_frames(start) <= self.policy.inline_max_frames {
            return;
        }
        self.recycle_stale(&sched, start);
        let Some(worker) = &self.worker else {
            return;
        };
        if let Ok(mut slot) = worker.exchange.request.try_lock() {
            *slot = Some((sched, start));
            worker.thread.unpark();
            self.loop_cue = Some(start);
        }
    }

    /// A bank the worker built for anything but `sched` at `at`: taken
    /// back (to go to the worker again), so it can build the one wanted.
    fn recycle_stale(&mut self, sched: &Arc<Schedule>, at: i64) {
        let Some(worker) = &self.worker else {
            return;
        };
        if self.spare.is_some() {
            return; // goes back first; never dropped here
        }
        let Ok(mut done) = worker.exchange.done.try_lock() else {
            return;
        };
        if done.as_ref().is_some_and(|d| d.2.at != at || !Arc::ptr_eq(&d.1, sched)) {
            self.spare = done.take().map(|d| d.0);
        }
    }

    /// Swap in the worker's bank if it is the one this playhead needs.
    fn try_adopt(&mut self, now: i64) -> bool {
        let (Some(p), Some(sched)) = (self.pending, self.adopted.clone()) else {
            return false;
        };
        if now < p.at {
            return false; // built for a frame still ahead
        }
        let Some((bank, sched, done)) = self.take_done(&sched, p.at) else {
            return false;
        };
        if now.saturating_sub(p.at) as u64 > self.policy.catch_up_max {
            // Came back too late to catch up: build it further on.
            self.spare = Some(bank);
            self.request(sched, now, Why::Seek);
            return false;
        }
        let mut bank = bank;
        std::mem::swap(&mut self.doc, &mut bank);
        if !self.scheduler.adopt(&mut self.doc, &done, &sched, now) {
            std::mem::swap(&mut self.doc, &mut bank);
            self.spare = Some(bank);
            return false;
        }
        self.spare = Some(bank);
        self.pending = None;
        // A cue taken on its frame starts as the full render does; anything
        // later comes in out of silence, faded.
        if p.why != Why::Cue || now != p.at {
            self.fade = (self.policy.fade_frames, self.policy.fade_frames);
        }
        true
    }

    /// Hand a spare bank back to the worker.
    fn return_spare(&mut self) {
        let (Some(worker), Some(_)) = (&self.worker, &self.spare) else {
            return;
        };
        if let Ok(mut idle) = worker.exchange.idle.try_lock()
            && idle.is_none()
        {
            *idle = self.spare.take();
            worker.thread.unpark();
        }
    }

    fn apply_fade(&mut self, out: &mut [f32]) {
        let (left, len) = self.fade;
        if left == 0 || len == 0 {
            return;
        }
        let mut left = left;
        for frame in out.as_chunks_mut::<2>().0 {
            if left == 0 {
                break;
            }
            let g = (len - left) as f32 / len as f32;
            frame[0] *= g;
            frame[1] *= g;
            left -= 1;
        }
        self.fade.0 = left;
    }

    /// Live input on the live bank, summed into `out`.
    fn add_live(&mut self, events: &[(u32, LiveEvent)], out: &mut [f32]) {
        if let Some(live) = self.live.as_deref_mut() {
            for (_, event) in events {
                match *event {
                    LiveEvent::NoteOn { note, .. } => self.live_held[usize::from(note & 127)] = true,
                    LiveEvent::NoteOff { note } => self.live_held[usize::from(note & 127)] = false,
                    LiveEvent::Cc { .. } | LiveEvent::Bend { .. } => {}
                }
            }
            add_rendered(live, events.iter().copied(), &self.id, &mut self.live_scratch, out);
        }
    }
}

/// `events` dispatched on `bank` at their frames, the gaps rendered into
/// `out` (cleared by the caller).
fn play_live(bank: &mut SamplerBank, id: &str, events: impl Iterator<Item = (u32, LiveEvent)>, out: &mut [f32]) {
    let frames = out.len() / 2;
    let mut off = 0usize;
    for (at, ev) in events {
        let at = (at as usize).min(frames);
        if at > off {
            bank.render(&mut out[off * 2..at * 2]);
            off = at;
        }
        match ev {
            LiveEvent::NoteOn { note, velocity } => bank.note_on(id, note, velocity.max(1)),
            LiveEvent::NoteOff { note } => bank.note_off(id, note),
            LiveEvent::Cc { cc, value } => bank.cc(id, cc, value),
            LiveEvent::Bend { raw } => bank.pitch_bend(id, raw),
        }
    }
    if frames > off {
        bank.render(&mut out[off * 2..frames * 2]);
    }
}

/// [`play_live`] into `scratch`, added to `out`.
fn add_rendered(bank: &mut SamplerBank, events: impl Iterator<Item = (u32, LiveEvent)>, id: &str, scratch: &mut [f32], out: &mut [f32]) {
    let Some(buf) = scratch.get_mut(..out.len()) else {
        return;
    };
    buf.fill(0.0);
    play_live(bank, id, events, buf);
    for (o, s) in out.iter_mut().zip(buf.iter()) {
        *o += *s;
    }
}

/// The most live events one block keeps.
const LIVE_EVENTS: usize = 1024;

/// How far (frames) a host's event may sit from the document's own and
/// still be it: the two round the same time to frames separately.
pub const SAME_FRAME: i64 = 2;

/// Whether `schedule` has a marker within [`SAME_FRAME`] of `frame` that
/// `matches`.
fn schedule_has(schedule: &Schedule, frame: i64, matches: impl Fn(&crate::document::RenderMarker) -> bool) -> bool {
    let from = u64::try_from(frame - SAME_FRAME).unwrap_or(0);
    let to = frame + SAME_FRAME;
    let first = schedule.markers.partition_point(|m| m.frame < from);
    schedule.markers[first..]
        .iter()
        .take_while(|m| i64::try_from(m.frame).unwrap_or(i64::MAX) <= to)
        .any(matches)
}

/// Whether a document note of `key` ends within [`SAME_FRAME`] of `frame`.
fn schedule_ends(schedule: &Schedule, frame: i64, key: u8) -> bool {
    let from = u64::try_from(frame - SAME_FRAME).unwrap_or(0);
    let to = frame + SAME_FRAME;
    let first = schedule.note_ends.partition_point(|(f, _)| *f < from);
    schedule.note_ends[first..]
        .iter()
        .take_while(|(f, _)| i64::try_from(*f).unwrap_or(i64::MAX) <= to)
        .any(|(_, k)| *k == key)
}

/// Whether the document sets controller `cc` within [`SAME_FRAME`] of
/// `frame`.
fn schedule_has_cc(schedule: &Schedule, frame: i64, cc: u8) -> bool {
    let from = u64::try_from(frame - SAME_FRAME).unwrap_or(0);
    let to = frame + SAME_FRAME;
    let first = schedule.events.partition_point(|e| e.frame < from);
    schedule.events[first..]
        .iter()
        .take_while(|e| i64::try_from(e.frame).unwrap_or(i64::MAX) <= to)
        .any(|e| matches!(e.kind, crate::document::DocEvent::Cc { cc: c, .. } if c == cc))
}
