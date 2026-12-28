//! FastTrackStudio's CLAP extensions, offered to every hosted plug-in
//! (`clap-extensions`, `docs/host-timeline.md`):
//!
//! - `com.fasttrackstudio.timeline-notes.draft/1` (draft): the notes that will
//!   reach it over any range, in quarter notes and seconds, with the tempo
//!   map; after every change the plug-in's own side of it is told which
//!   range changed (`docs/specs/clap-timeline-notes.md`).
//! - `com.fasttrackstudio.host-timeline/1`: its track's whole notes,
//!   controllers and tempo map ([`Fts::set_timeline`]), read on the main
//!   thread, its revision lock-free from any thread; and the claim of their
//!   playback, kept for the engine to read.
//! - `com.fasttrackstudio.host-actions/1`: the engine's actions (whatever
//!   [`crate::Setup::actions`] answers), and subscriptions to their events;
//!   the topic `timeline` is answered here: `{"revision": N}` after every
//!   change.
//! - `com.fasttrackstudio.host-events/1` is the plug-in's: events reach it
//!   through it, on the main thread.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicPtr, AtomicU64, Ordering},
    },
};

use clack_host::extensions::prelude::*;
use clap_extensions::{
    ExtError,
    host::{EventSink, HostActions, HostActionsLookup, HostActionsVtable, HostTimeline, HostTimelineLookup, HostTimelineVtable},
    sys::{FTS_EXT_HOST_ACTIONS, FTS_EXT_HOST_TIMELINE, fts_host_actions, fts_host_timeline},
    timeline::{Control as ClapControl, Ctrl, Note, Tempo, TempoShape, Timeline},
    timeline_notes::{
        FTS_EXT_TIMELINE_NOTES, FTS_EXT_TIMELINE_NOTES_2, HostTimelineNotes, HostTimelineNotes2Vtable, HostTimelineNotesLookup,
        HostTimelineNotesVtable, NotesTimeline, PluginTimelineNotesClient, ReadRange, Region, TimelineCtrl, TimelineExpression,
        TimelineNote, fts_host_timeline_notes, qn_at, seconds_at,
    },
};
use clap_sys::{host::clap_host, plugin::clap_plugin};
use plugin_host::{Control, ExpressionKind, TrackTimeline};

use crate::handlers::Host;

/// The topic whose events say the timeline changed.
pub const TIMELINE_TOPIC: &str = "timeline";

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One instance's side of the FTS extensions.
pub struct Fts {
    revision: AtomicU64,
    timeline: Mutex<Option<Timeline>>,
    /// The same timeline as `timeline-notes.draft/1` reads it (seconds too).
    notes: Mutex<Option<NotesTimeline>>,
    claimed: AtomicBool,
    /// The plug-in, once made: where its `host-events/1` is.
    plugin: AtomicPtr<clap_plugin>,
    /// The engine's actions, if the host was given them.
    actions: Option<Arc<dyn HostActions>>,
    /// Subscriptions to `timeline`, answered here.
    timeline_subscriptions: Mutex<BTreeMap<u64, EventSink>>,
    next_subscription: AtomicU64,
}

impl Fts {
    pub(crate) fn new(actions: Option<Arc<dyn HostActions>>) -> Fts {
        Fts {
            revision: AtomicU64::new(0),
            timeline: Mutex::new(None),
            notes: Mutex::new(None),
            claimed: AtomicBool::new(false),
            plugin: AtomicPtr::new(std::ptr::null_mut()),
            actions,
            timeline_subscriptions: Mutex::default(),
            // Ours count down from the top, the engine's up from 1.
            next_subscription: AtomicU64::new(u64::MAX),
        }
    }

    /// The plug-in it serves, once made (main thread).
    pub(crate) fn set_plugin(&self, plugin: *const clap_plugin) {
        self.plugin.store(plugin.cast_mut(), Ordering::Release);
    }

    /// Its track's timeline now. A different one moves the revision, tells
    /// every `timeline` subscriber, and tells the plug-in's
    /// `timeline-notes.draft/1` which range changed (main thread). Whether it
    /// changed.
    pub fn set_timeline(&self, timeline: Option<&TrackTimeline>) -> bool {
        // host-timeline/1 omits the loop and regions. Compare both
        // representations at the current revision before advancing it.
        let previous = self.revision.load(Ordering::Acquire);
        let mut converted = timeline.map(|track| Timeline {
            revision: previous,
            ..convert(track)
        });
        let mut notes = timeline.zip(converted.as_ref()).map(|(track, simple)| notes_of(track, simple));
        let mut held = lock(&self.timeline);
        let mut held_notes = lock(&self.notes);
        if *held == converted && *held_notes == notes {
            return false;
        }
        let revision = match (&mut converted, &mut notes) {
            (Some(simple), Some(full)) => {
                simple.revision = previous + 1;
                full.revision = simple.revision;
                full.revision
            }
            _ => 0,
        };
        let changed = match (held_notes.as_ref(), notes.as_ref()) {
            (Some(old), Some(new)) => old.changed_range(new),
            _ => Some((f64::NEG_INFINITY, f64::INFINITY)),
        };
        *held = converted;
        *held_notes = notes;
        drop(held_notes);
        self.revision.store(revision, Ordering::Release);
        drop(held);
        let event = format!("{{\"revision\": {revision}}}");
        for (subscription, sink) in lock(&self.timeline_subscriptions).iter() {
            sink.send(*subscription, TIMELINE_TOPIC, &event);
        }
        // No lock is held: the plug-in reads again from inside `changed`.
        let plugin = self.plugin.load(Ordering::Acquire);
        if let Some((from_qn, to_qn)) = changed
            // SAFETY: the plug-in this host made, on the main thread.
            && let Some(client) = (!plugin.is_null()).then(|| unsafe { PluginTimelineNotesClient::query(plugin) }).flatten()
        {
            client.changed(revision, from_qn, to_qn);
        }
        true
    }

    pub fn playback_claimed(&self) -> bool {
        self.claimed.load(Ordering::Acquire)
    }
}

/// The contract's timeline as the extension's.
fn convert(timeline: &TrackTimeline) -> Timeline {
    Timeline {
        revision: 0,
        end_qn: timeline.end_qn,
        notes: timeline
            .notes
            .iter()
            .map(|note| Note {
                start_qn: note.start_qn,
                end_qn: note.end_qn,
                channel: note.channel,
                key: note.key,
                velocity: note.velocity,
                release_velocity: note.release_velocity,
            })
            .collect(),
        ctrls: timeline
            .controls
            .iter()
            .map(|control| Ctrl {
                qn: control.qn,
                channel: control.channel,
                control: match control.control {
                    Control::Cc { controller, value } => ClapControl::Cc { controller, value },
                    Control::PitchBend { value } => ClapControl::PitchBend(value),
                    Control::ChannelPressure { value } => ClapControl::ChannelPressure(value),
                    Control::PolyPressure { key, value } => ClapControl::PolyPressure { key, value },
                    Control::Program { program } => ClapControl::Program(program),
                },
            })
            .collect(),
        tempo: timeline
            .tempo
            .iter()
            .map(|point| Tempo {
                qn: point.qn,
                seconds: point.seconds,
                bpm: point.bpm,
                numerator: point.numerator,
                denominator: point.denominator,
                shape: if point.ramp { TempoShape::Ramp } else { TempoShape::Step },
            })
            .collect(),
    }
}

/// The contract's timeline as `timeline-notes.draft/1` reads it: each position
/// in seconds too, from the tempo map's anchors. The host's MIDI
/// processing is already in it (the engine plays exactly this).
fn notes_of(timeline: &TrackTimeline, converted: &Timeline) -> NotesTimeline {
    let tempo = converted.tempo.clone();
    let seconds = |qn| seconds_at(&tempo, qn);
    NotesTimeline {
        revision: converted.revision,
        from_qn: f64::NEG_INFINITY,
        to_qn: f64::INFINITY,
        end_qn: timeline.end_qn,
        loop_qn: timeline.loop_qn,
        processed: true,
        notes: timeline
            .notes
            .iter()
            .map(|n| TimelineNote {
                start_qn: n.start_qn,
                end_qn: n.end_qn,
                start_seconds: seconds(n.start_qn),
                end_seconds: seconds(n.end_qn),
                note_id: n.id.unwrap_or(-1),
                port: 0,
                channel: n.channel & 0x0f,
                key: n.key & 0x7f,
                velocity: n.velocity.clamp(1, 127),
                release_velocity: n.release_velocity & 0x7f,
                articulation: n.articulation,
            })
            .collect(),
        ctrls: converted
            .ctrls
            .iter()
            .map(|c| TimelineCtrl {
                qn: c.qn,
                seconds: seconds(c.qn),
                port: 0,
                channel: c.channel,
                control: c.control,
            })
            .collect(),
        expressions: timeline
            .expressions
            .iter()
            .map(|e| TimelineExpression {
                qn: e.qn,
                seconds: seconds(e.qn),
                note_index: e.note,
                expression_id: clap_expression(e.kind),
                value: e.value,
            })
            .collect(),
        regions: timeline
            .regions
            .iter()
            .map(|r| Region {
                start_qn: r.start_qn,
                end_qn: r.end_qn,
                start_seconds: seconds(r.start_qn),
                end_seconds: seconds(r.end_qn),
            })
            .collect(),
        articulations: timeline.articulations.clone(),
        tempo,
    }
}

/// A note expression's CLAP id (`CLAP_NOTE_EXPRESSION_*`, in the
/// contract's order).
fn clap_expression(kind: ExpressionKind) -> i16 {
    match kind {
        ExpressionKind::Volume => 0,
        ExpressionKind::Pan => 1,
        ExpressionKind::Tuning => 2,
        ExpressionKind::Vibrato => 3,
        ExpressionKind::Expression => 4,
        ExpressionKind::Brightness => 5,
        ExpressionKind::Pressure => 6,
    }
}

impl HostTimelineNotes for Fts {
    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn read(&self, range: ReadRange) -> Option<NotesTimeline> {
        let held = lock(&self.notes);
        let notes = held.as_ref()?;
        Some(match range {
            ReadRange::Qn(from, to) => notes.range(from, to),
            ReadRange::Seconds(from, to) => notes.range(qn_at(&notes.tempo, from), qn_at(&notes.tempo, to)),
        })
    }

    fn set_playback_claimed(&self, claimed: bool) -> bool {
        self.claimed.store(claimed, Ordering::Release);
        true
    }
}

impl HostTimeline for Fts {
    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn read(&self) -> Option<Timeline> {
        lock(&self.timeline).clone()
    }

    /// Kept for the engine to read: it stops sending the track's notes.
    fn set_playback_claimed(&self, claimed: bool) -> bool {
        self.claimed.store(claimed, Ordering::Release);
        true
    }
}

impl HostActions for Fts {
    fn list(&self) -> Result<String, ExtError> {
        self.actions.as_ref().ok_or(ExtError::Unsupported)?.list()
    }

    fn describe(&self, id: &str) -> Result<String, ExtError> {
        self.actions.as_ref().ok_or(ExtError::Unsupported)?.describe(id)
    }

    fn run(&self, id: &str, args_json: &str) -> Result<String, ExtError> {
        self.actions.as_ref().ok_or(ExtError::Unsupported)?.run(id, args_json)
    }

    fn subscribe(&self, topic: &str, sink: EventSink) -> Option<u64> {
        if topic == TIMELINE_TOPIC {
            let subscription = self.next_subscription.fetch_sub(1, Ordering::Relaxed);
            lock(&self.timeline_subscriptions).insert(subscription, sink);
            return Some(subscription);
        }
        self.actions.as_ref()?.subscribe(topic, sink)
    }

    fn unsubscribe(&self, subscription: u64) {
        if lock(&self.timeline_subscriptions).remove(&subscription).is_none()
            && let Some(actions) = &self.actions
        {
            actions.unsubscribe(subscription);
        }
    }

    fn load_file(&self, reference: &str, blake3: Option<&str>) -> Result<Vec<u8>, ExtError> {
        self.actions
            .as_ref()
            .ok_or_else(|| ExtError::NotFound(reference.into()))?
            .load_file(reference, blake3)
    }
}

/// The instance's [`Fts`], from the raw host a plug-in calls with.
pub(crate) struct Lookup;

/// # Safety
///
/// `host` is a `clap_host` this host gave a plug-in.
unsafe fn fts_of(host: *const clap_host) -> Option<Arc<Fts>> {
    // SAFETY: as the caller promises; clack checks it's its own.
    unsafe { HostWrapper::<Host>::handle(host.cast(), |wrapper| Ok(Arc::clone(&wrapper.shared().fts))) }
}

impl HostTimelineLookup for Lookup {
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostTimeline>> {
        // SAFETY: the plug-in's own host.
        unsafe { fts_of(host) }.map(|fts| fts as Arc<dyn HostTimeline>)
    }
}

impl HostTimelineNotesLookup for Lookup {
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostTimelineNotes>> {
        // SAFETY: the plug-in's own host.
        unsafe { fts_of(host) }.map(|fts| fts as Arc<dyn HostTimelineNotes>)
    }
}

impl HostActionsLookup for Lookup {
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostActions>> {
        // SAFETY: the plug-in's own host.
        unsafe { fts_of(host) }.map(|fts| fts as Arc<dyn HostActions>)
    }

    unsafe fn event_sink(host: *const clap_host) -> Option<EventSink> {
        // SAFETY: the plug-in's own host.
        let plugin = unsafe { fts_of(host) }?.plugin.load(Ordering::Acquire);
        // SAFETY: the plug-in this host made, on the main thread (where
        // `subscribe` is called).
        (!plugin.is_null()).then(|| unsafe { EventSink::query(plugin) }).flatten()
    }
}

/// `host-timeline/1`, as clack registers an extension.
#[derive(Copy, Clone)]
pub(crate) struct HostTimelineExtension(#[allow(dead_code)] RawExtension<HostExtensionSide, fts_host_timeline>);

// SAFETY: the id is `host-timeline/1`'s, and the struct is its vtable.
unsafe impl Extension for HostTimelineExtension {
    const IDENTIFIERS: &[&std::ffi::CStr] = &[FTS_EXT_HOST_TIMELINE];
    type ExtensionSide = HostExtensionSide;

    unsafe fn from_raw(raw: RawExtension<Self::ExtensionSide>) -> Self {
        // SAFETY: the caller gives a pointer of this extension's type.
        Self(unsafe { raw.cast() })
    }
}

// SAFETY: the implementation is `host-timeline/1`'s vtable, answering
// through this host's wrapper.
unsafe impl ExtensionImplementation<Host> for HostTimelineExtension {
    const IMPLEMENTATION: RawExtensionImplementation = RawExtensionImplementation::new(&HostTimelineVtable::<Lookup>::VTABLE);
}

/// `timeline-notes.draft/1`'s host side, as clack registers an extension.
#[derive(Copy, Clone)]
pub(crate) struct TimelineNotesExtension(#[allow(dead_code)] RawExtension<HostExtensionSide, fts_host_timeline_notes>);

// SAFETY: the id is `timeline-notes.draft/1`'s, and the struct is its host vtable.
unsafe impl Extension for TimelineNotesExtension {
    const IDENTIFIERS: &[&std::ffi::CStr] = &[FTS_EXT_TIMELINE_NOTES];
    type ExtensionSide = HostExtensionSide;

    unsafe fn from_raw(raw: RawExtension<Self::ExtensionSide>) -> Self {
        // SAFETY: the caller gives a pointer of this extension's type.
        Self(unsafe { raw.cast() })
    }
}

// SAFETY: the implementation is `timeline-notes.draft/1`'s host vtable, answering
// through this host's wrapper.
unsafe impl ExtensionImplementation<Host> for TimelineNotesExtension {
    const IMPLEMENTATION: RawExtensionImplementation = RawExtensionImplementation::new(&HostTimelineNotesVtable::<Lookup>::VTABLE);
}

/// `timeline-notes.draft/2`'s host side: version 1's calls, its `read`
/// writing version 2's stream (each note's typed articulation).
#[derive(Copy, Clone)]
pub(crate) struct TimelineNotes2Extension(#[allow(dead_code)] RawExtension<HostExtensionSide, fts_host_timeline_notes>);

// SAFETY: the id is `timeline-notes.draft/2`'s, and the struct is its host
// vtable (version 1's layout).
unsafe impl Extension for TimelineNotes2Extension {
    const IDENTIFIERS: &[&std::ffi::CStr] = &[FTS_EXT_TIMELINE_NOTES_2];
    type ExtensionSide = HostExtensionSide;

    unsafe fn from_raw(raw: RawExtension<Self::ExtensionSide>) -> Self {
        // SAFETY: the caller gives a pointer of this extension's type.
        Self(unsafe { raw.cast() })
    }
}

// SAFETY: the implementation is `timeline-notes.draft/2`'s host vtable,
// answering through this host's wrapper.
unsafe impl ExtensionImplementation<Host> for TimelineNotes2Extension {
    const IMPLEMENTATION: RawExtensionImplementation = RawExtensionImplementation::new(&HostTimelineNotes2Vtable::<Lookup>::VTABLE);
}

/// `host-actions/1`, as clack registers an extension.
#[derive(Copy, Clone)]
pub(crate) struct HostActionsExtension(#[allow(dead_code)] RawExtension<HostExtensionSide, fts_host_actions>);

// SAFETY: the id is `host-actions/1`'s, and the struct is its vtable.
unsafe impl Extension for HostActionsExtension {
    const IDENTIFIERS: &[&std::ffi::CStr] = &[FTS_EXT_HOST_ACTIONS];
    type ExtensionSide = HostExtensionSide;

    unsafe fn from_raw(raw: RawExtension<Self::ExtensionSide>) -> Self {
        // SAFETY: the caller gives a pointer of this extension's type.
        Self(unsafe { raw.cast() })
    }
}

// SAFETY: the implementation is `host-actions/1`'s vtable, answering
// through this host's wrapper.
unsafe impl ExtensionImplementation<Host> for HostActionsExtension {
    const IMPLEMENTATION: RawExtensionImplementation = RawExtensionImplementation::new(&HostActionsVtable::<Lookup>::VTABLE);
}

#[test]
fn a_loop_alone_changes_the_timeline_seen_by_a_plugin() {
    let host = Fts::new(None);
    let mut track = TrackTimeline::default();
    for (revision, range) in [(1, None), (2, Some((1., 4.))), (3, Some((2., 5.))), (4, None)] {
        track.loop_qn = range;
        assert!(host.set_timeline(Some(&track)));
        assert!(!host.set_timeline(Some(&track)));
        let read = HostTimelineNotes::read(&host, ReadRange::Qn(0., 8.)).unwrap();
        assert_eq!((read.revision, read.loop_qn), (revision, range));
        assert_eq!(HostTimeline::revision(&host), revision);
    }
}
