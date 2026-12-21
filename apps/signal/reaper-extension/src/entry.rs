//! `ReaperPluginEntry`, the function it registers, and the table's lookup.
//!
//! The extension never keeps a plug-in's `clap_host` past a call the
//! plug-in makes with it: a host is destroyed with its plug-in, and REAPER
//! says nothing when. So there is no timer. `revision` is an atomic; when
//! the plug-in calls on REAPER's main thread (its host's `clap.thread-check`),
//! the track is read again first if the project changed since.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use clap_extensions::timeline_notes::{
    HostTimelineNotes, HostTimelineNotes2Vtable, HostTimelineNotesLookup, HostTimelineNotesVtable, NotesTimeline, ReadRange,
    fts_host_timeline_notes, qn_at, reaper_plugin_info,
};
use clap_sys::ext::thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check};
use clap_sys::host::clap_host;

use crate::read::{self, Item, Marker};
use crate::reaper::{Api, Ptr};

/// What the extension registers: `API_` and
/// [`clap_extensions::timeline_notes::FTS_TIMELINE_NOTES_FOR_CLAP`].
pub const API_NAME: &CStr = c"API_FTS_TimelineNotesForClap";

/// REAPER's API, from the extension's load.
static API: OnceLock<Api> = OnceLock::new();
/// REAPER's `Register`, to unregister at unload.
static REGISTER: OnceLock<unsafe extern "C" fn(name: *const c_char, info: *mut c_void) -> i32> = OnceLock::new();
/// Each plug-in instance that asked, by its `clap_host`.
static INSTANCES: Mutex<BTreeMap<usize, Arc<Instance>>> = Mutex::new(BTreeMap::new());

/// REAPER loads the extension with its API, and unloads it with `rec` NULL.
///
/// # Safety
///
/// REAPER's call: `rec` is its `reaper_plugin_info_t`, or NULL.
#[unsafe(no_mangle)]
#[allow(non_snake_case)]
pub unsafe extern "C" fn ReaperPluginEntry(_instance: *mut c_void, rec: *const reaper_plugin_info) -> i32 {
    if rec.is_null() {
        if let Some(register) = REGISTER.get() {
            let name = c"-API_FTS_TimelineNotesForClap";
            // SAFETY: REAPER's `Register`; the "-" prefix unregisters.
            let _ = unsafe { register(name.as_ptr(), timeline_notes_for_clap as *const () as *mut c_void) };
        }
        return 0;
    }
    // A REAPER without what the extension needs gets an extension that
    // serves nothing, still loaded: answering anything but 1 has REAPER
    // unload the library, and REAPER 7.86 then crashes on exit (seen).
    // SAFETY: REAPER's struct.
    let (Some(get_func), Some(register)) = (unsafe { (*rec).get_func }, unsafe { (*rec).register }) else {
        return 1;
    };
    // SAFETY: REAPER's `GetFunc`, each name with the signature `Api` declares.
    let Some(api) = (unsafe { Api::load(get_func) }) else {
        return 1;
    };
    let _ = API.set(api);
    let _ = REGISTER.set(register);
    // SAFETY: REAPER's `Register`, with the function's address. Loaded
    // either way (see above).
    let _ = unsafe { register(API_NAME.as_ptr(), timeline_notes_for_clap as *const () as *mut c_void) };
    1
}

/// `FTS_TimelineNotesForClap`: the `timeline-notes.draft/{version}`
/// table for the plug-in whose host this is, or NULL when it sits nowhere
/// with a timeline (neither on a track nor on a take). Main thread.
///
/// # Safety
///
/// `host` is the calling plug-in's own `clap_host`.
pub unsafe extern "C" fn timeline_notes_for_clap(host: *const clap_host, version: u32) -> *const fts_host_timeline_notes {
    let Some(api) = API.get() else { return std::ptr::null() };
    if host.is_null() {
        return std::ptr::null();
    }
    // SAFETY: the plug-in's own live host; REAPER's function for it
    // (6.80+), with that host.
    let placed = unsafe { crate::reaper::context_of(host) }
        .is_some_and(|context| !unsafe { context(host, 1) }.is_null() || !unsafe { context(host, 2) }.is_null());
    if !placed {
        return std::ptr::null();
    }
    let instance = Arc::clone(
        INSTANCES
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(host as usize)
            .or_insert_with(|| Arc::new(Instance::new(host as usize))),
    );
    // SAFETY: the plug-in's own call, on the main thread.
    unsafe { instance.refresh(api, true) };
    let table = match version {
        2 => HostTimelineNotes2Vtable::<Lookup>::as_ptr(),
        1 => HostTimelineNotesVtable::<Lookup>::as_ptr(),
        _ => return std::ptr::null(),
    };
    table.cast()
}

/// One plug-in instance: its host, and the last read of its track.
struct Instance {
    host: usize,
    revision: AtomicU64,
    /// The project's state count at the last read; -1 before it.
    seen: AtomicI64,
    last: Mutex<Option<NotesTimeline>>,
}

impl Instance {
    fn new(host: usize) -> Self {
        Self {
            host,
            revision: AtomicU64::new(0),
            seen: AtomicI64::new(-1),
            last: Mutex::new(None),
        }
    }

    fn host(&self) -> *const clap_host {
        self.host as *const clap_host
    }

    /// Whether the plug-in is calling from REAPER's main thread, by its
    /// host's `clap.thread-check` (no answer: not).
    fn on_main_thread(&self) -> bool {
        let host = self.host();
        // SAFETY: the plug-in's live host (it is calling with it).
        let Some(get) = (unsafe { (*host).get_extension }) else {
            return false;
        };
        // SAFETY: as above; the id is NUL-terminated.
        let check = unsafe { get(host, CLAP_EXT_THREAD_CHECK.as_ptr()) }.cast::<clap_host_thread_check>();
        // SAFETY: the host's table, when it has one.
        !check.is_null() && unsafe { (*check).is_main_thread }.is_some_and(|f| unsafe { f(host) })
    }

    /// Read the track again if the project changed (or `always`), and move
    /// `revision` when what it plays did.
    ///
    /// # Safety
    ///
    /// Main thread; the instance's host is live (the plug-in is calling).
    unsafe fn refresh(&self, api: &Api, always: bool) {
        let host = self.host();
        // SAFETY: the plug-in's live host.
        let Some(context) = (unsafe { crate::reaper::context_of(host) }) else {
            return;
        };
        // SAFETY: REAPER's function, its host, the main thread. A plug-in on
        // a take (item FX) has a take; on a track, a track.
        let (track, take, project) = unsafe { (context(host, 1), context(host, 2), context(host, 3)) };
        // SAFETY: as above.
        let count = i64::from(unsafe { (api.GetProjectStateChangeCount)(project) });
        if !always && count == self.seen.load(Ordering::Acquire) {
            return;
        }
        self.seen.store(count, Ordering::Release);
        // SAFETY: as above; the pointers checked before they're read.
        let read = unsafe {
            if !take.is_null() && (api.ValidatePtr2)(project, take, c"MediaItem_Take*".as_ptr()) {
                Some(read_take(api, project, take))
            } else if !track.is_null() && (api.ValidatePtr2)(project, track, c"MediaTrack*".as_ptr()) {
                Some(read_track(api, project, track))
            } else {
                None
            }
        };
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if *last != read {
            *last = read;
            if last.is_some() {
                self.revision.fetch_add(1, Ordering::AcqRel);
            } else {
                self.revision.store(0, Ordering::Release);
            }
        }
    }
}

impl HostTimelineNotes for Instance {
    fn revision(&self) -> u64 {
        if self.on_main_thread()
            && let Some(api) = API.get()
        {
            // SAFETY: the main thread, the plug-in's live host.
            unsafe { self.refresh(api, false) };
        }
        self.revision.load(Ordering::Acquire)
    }

    fn read(&self, range: ReadRange) -> Option<NotesTimeline> {
        if let Some(api) = API.get() {
            // SAFETY: `read` is main-thread by contract; the host is live.
            unsafe { self.refresh(api, false) };
        }
        let mut timeline = self.last.lock().unwrap_or_else(PoisonError::into_inner).clone()?;
        timeline.revision = self.revision.load(Ordering::Acquire);
        Some(match range {
            ReadRange::Qn(a, b) => timeline.range(a, b),
            ReadRange::Seconds(a, b) => timeline.range(qn_at(&timeline.tempo, a), qn_at(&timeline.tempo, b)),
        })
    }

    /// REAPER keeps sending the items' notes: the plug-in plays the
    /// document and drops them (its rule for a host that refuses).
    fn set_playback_claimed(&self, _claimed: bool) -> bool {
        false
    }
}

/// Finds the [`Instance`] behind the plug-in's host.
struct Lookup;

impl HostTimelineNotesLookup for Lookup {
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostTimelineNotes>> {
        let instances = INSTANCES.lock().unwrap_or_else(PoisonError::into_inner);
        instances.get(&(host as usize)).map(|i| Arc::clone(i) as Arc<dyn HostTimelineNotes>)
    }
}

/// The track's MIDI items (each its active take) and the project's tempo
/// map and loop, through REAPER, as [`read::timeline_of`] takes them.
///
/// # Safety
///
/// Main thread; `track` a valid track of `project`.
unsafe fn read_track(api: &Api, project: Ptr, track: Ptr) -> NotesTimeline {
    // SAFETY: REAPER's functions on its main thread, with pointers it gave.
    let sources: Vec<(Ptr, Ptr)> = unsafe {
        (0..(api.GetTrackNumMediaItems)(track))
            .map(|i| (api.GetTrackMediaItem)(track, i))
            .map(|item| (item, if item.is_null() { item } else { (api.GetActiveTake)(item) }))
            .collect()
    };
    // SAFETY: as above.
    unsafe { read_items(api, project, &sources) }
}

/// What a plug-in on a take (item FX) plays: that take's item alone, with
/// the project's tempo map and loop.
///
/// # Safety
///
/// Main thread; `take` a valid take of `project`.
unsafe fn read_take(api: &Api, project: Ptr, take: Ptr) -> NotesTimeline {
    // SAFETY: REAPER's functions on its main thread, with pointers it gave.
    unsafe { read_items(api, project, &[((api.GetMediaItemTake_Item)(take), take)]) }
}

/// `sources` (item and take), each read when the take is MIDI.
///
/// # Safety
///
/// Main thread; every pointer REAPER's, of `project`.
unsafe fn read_items(api: &Api, project: Ptr, sources: &[(Ptr, Ptr)]) -> NotesTimeline {
    let mut items = Vec::new();
    // SAFETY: REAPER's functions on its main thread, with pointers it gave.
    unsafe {
        for &(item, take) in sources {
            if item.is_null() || take.is_null() || !(api.TakeIsMIDI)(take) {
                continue;
            }
            let position = (api.GetMediaItemInfo_Value)(item, c"D_POSITION".as_ptr());
            let length = (api.GetMediaItemInfo_Value)(item, c"D_LENGTH".as_ptr());
            let muted = (api.GetMediaItemInfo_Value)(item, c"B_MUTE".as_ptr()) != 0.0;
            // Looped: the source again every its length (in QN for MIDI),
            // at the take's playrate.
            let repeat_qn = ((api.GetMediaItemInfo_Value)(item, c"B_LOOPSRC".as_ptr()) != 0.0)
                .then(|| {
                    let source = (api.GetMediaItemTake_Source)(take);
                    let mut in_qn = false;
                    let length = if source.is_null() {
                        0.0
                    } else {
                        (api.GetMediaSourceLength)(source, &mut in_qn)
                    };
                    let rate = (api.GetMediaItemTakeInfo_Value)(take, c"D_PLAYRATE".as_ptr());
                    (in_qn && length > 0.0 && rate > 0.0).then_some(length / rate)
                })
                .flatten();
            let (mut notes, mut ccs, mut texts) = (0, 0, 0);
            (api.MIDI_CountEvts)(take, &mut notes, &mut ccs, &mut texts);
            let mut read = Item {
                start_qn: (api.TimeMap2_timeToQN)(project, position),
                end_qn: (api.TimeMap2_timeToQN)(project, position + length),
                muted,
                repeat_qn,
                ..Item::default()
            };
            for n in 0..notes {
                let (mut selected, mut muted, mut start, mut end, mut chan, mut pitch, mut vel) = (false, false, 0.0, 0.0, 0, 0, 0);
                if !(api.MIDI_GetNote)(
                    take,
                    n,
                    &mut selected,
                    &mut muted,
                    &mut start,
                    &mut end,
                    &mut chan,
                    &mut pitch,
                    &mut vel,
                ) {
                    continue;
                }
                read.notes.push(read::Note {
                    start_qn: (api.MIDI_GetProjQNFromPPQPos)(take, start),
                    end_qn: (api.MIDI_GetProjQNFromPPQPos)(take, end),
                    start_seconds: (api.MIDI_GetProjTimeFromPPQPos)(take, start),
                    end_seconds: (api.MIDI_GetProjTimeFromPPQPos)(take, end),
                    channel: u8::try_from(chan.clamp(0, 15)).unwrap_or(0),
                    key: u8::try_from(pitch.clamp(0, 127)).unwrap_or(0),
                    velocity: u8::try_from(vel.clamp(0, 127)).unwrap_or(0),
                    muted,
                });
            }
            for c in 0..ccs {
                let (mut selected, mut muted, mut at, mut chanmsg, mut chan, mut msg2, mut msg3) = (false, false, 0.0, 0, 0, 0, 0);
                if !(api.MIDI_GetCC)(
                    take,
                    c,
                    &mut selected,
                    &mut muted,
                    &mut at,
                    &mut chanmsg,
                    &mut chan,
                    &mut msg2,
                    &mut msg3,
                ) {
                    continue;
                }
                if let Some(control) = read::control_of(chanmsg, msg2, msg3) {
                    read.ctrls.push(read::Ctrl {
                        qn: (api.MIDI_GetProjQNFromPPQPos)(take, at),
                        seconds: (api.MIDI_GetProjTimeFromPPQPos)(take, at),
                        channel: u8::try_from(chan.clamp(0, 15)).unwrap_or(0),
                        control,
                        muted,
                    });
                }
            }
            items.push(read);
        }
        let mut markers = Vec::new();
        for m in 0..(api.CountTempoTimeSigMarkers)(project) {
            let (mut seconds, mut measure, mut beat, mut bpm, mut num, mut den, mut linear) = (0.0, 0, 0.0, 120.0, 0, 0, false);
            if (api.GetTempoTimeSigMarker)(
                project,
                m,
                &mut seconds,
                &mut measure,
                &mut beat,
                &mut bpm,
                &mut num,
                &mut den,
                &mut linear,
            ) {
                markers.push(Marker {
                    qn: (api.TimeMap2_timeToQN)(project, seconds),
                    seconds,
                    bpm,
                    numerator: num,
                    denominator: den,
                    linear,
                });
            }
        }
        let (mut bpm, mut bpi) = (120.0, 4.0);
        (api.GetProjectTimeSignature2)(project, &mut bpm, &mut bpi);
        let looping = (api.GetSetRepeatEx)(project, -1) != 0;
        let (mut start, mut end) = (0.0, 0.0);
        (api.GetSet_LoopTimeRange2)(project, false, true, &mut start, &mut end, false);
        let loop_qn = (looping && end > start).then(|| ((api.TimeMap2_timeToQN)(project, start), (api.TimeMap2_timeToQN)(project, end)));
        read::timeline_of(&items, read::tempo_of(&markers, bpm), loop_qn, 0)
    }
}
