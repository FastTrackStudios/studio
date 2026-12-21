//! `timeline-notes.draft/1` across a real C ABI boundary, both directions: a
//! `clap_host` in memory answers the host's side, the plug-in's client
//! reads ranges in QN and seconds and claims playback; a `clap_plugin` in
//! memory answers the plug-in's side and the host's client tells it what
//! changed. And the data's own rules: the stream, range reads, the tempo
//! map's seconds, the changed range.

use std::ffi::{CStr, c_char, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use clap_sys::host::clap_host;
use clap_sys::plugin::{clap_plugin, clap_plugin_descriptor};
use clap_sys::version::CLAP_VERSION;

use crate::timeline::{Control, Tempo, TempoShape};
use crate::timeline_notes::{
    FTS_EXT_TIMELINE_NOTES, FTS_EXT_TIMELINE_NOTES_2, HostTimelineNotes, HostTimelineNotes2Vtable, HostTimelineNotesClient,
    HostTimelineNotesLookup, HostTimelineNotesVtable, NotesTimeline, PluginTimelineNotes, PluginTimelineNotesClient,
    PluginTimelineNotesLookup, PluginTimelineNotesVtable, ReadRange, Region, TimelineCtrl, TimelineExpression, TimelineNote, qn_at,
    seconds_at,
};

fn tempo() -> Vec<Tempo> {
    // 120 bpm for 4 QN (2 s), then a ramp 120 → 60 over 4 QN, then 60.
    let ramp_seconds = 60.0 / -7.5 * (60.0f64 / 120.0).ln(); // 60/k · ln(b1/b0), k = −7.5
    vec![
        Tempo {
            qn: 0.0,
            seconds: 0.0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            shape: TempoShape::Step,
        },
        Tempo {
            qn: 4.0,
            seconds: 2.0,
            bpm: 120.0,
            numerator: 4,
            denominator: 4,
            shape: TempoShape::Ramp,
        },
        Tempo {
            qn: 8.0,
            seconds: 2.0 + ramp_seconds,
            bpm: 60.0,
            numerator: 3,
            denominator: 4,
            shape: TempoShape::Step,
        },
    ]
}

fn note(start_qn: f64, end_qn: f64, channel: u8, key: u8, velocity: u8) -> TimelineNote {
    let t = tempo();
    TimelineNote {
        start_qn,
        end_qn,
        start_seconds: seconds_at(&t, start_qn),
        end_seconds: seconds_at(&t, end_qn),
        note_id: (key as i32) << 8 | i32::from(channel),
        port: 0,
        channel,
        key,
        velocity,
        release_velocity: 64,
        // The slow note's typed articulation (version 2).
        articulation: (key == 62).then_some(0),
    }
}

/// [`song`] as version 1 carries it: no typed articulations.
fn song_v1() -> NotesTimeline {
    let mut song = song();
    song.articulations.clear();
    for note in &mut song.notes {
        note.articulation = None;
    }
    song
}

fn cc(qn: f64, channel: u8, controller: u8, value: u8) -> TimelineCtrl {
    TimelineCtrl {
        qn,
        seconds: seconds_at(&tempo(), qn),
        port: 0,
        channel,
        control: Control::Cc { controller, value },
    }
}

/// Two legato lines, an articulation CC before the range reads, a bend, an
/// expression on one note, a loop and a region.
fn song() -> NotesTimeline {
    NotesTimeline {
        revision: 7,
        from_qn: f64::NEG_INFINITY,
        to_qn: f64::INFINITY,
        end_qn: 12.0,
        loop_qn: Some((4.0, 8.0)),
        processed: true,
        articulations: vec!["legato".into()],
        notes: vec![
            note(0.0, 2.1, 0, 60, 90),
            note(1.0, 3.1, 1, 48, 80),
            note(2.0, 4.1, 0, 62, 30),
            note(4.0, 6.0, 0, 65, 110),
            note(9.0, 10.0, 0, 67, 100),
        ],
        ctrls: vec![
            cc(0.0, 0, 58, 2),
            cc(0.5, 0, 1, 80),
            cc(1.5, 0, 1, 96),
            TimelineCtrl {
                qn: 3.0,
                seconds: 1.5,
                port: 0,
                channel: 1,
                control: Control::PitchBend(8_704),
            },
            cc(5.0, 0, 1, 40),
        ],
        expressions: vec![TimelineExpression {
            qn: 4.5,
            seconds: seconds_at(&tempo(), 4.5),
            note_index: 3,
            expression_id: 3,
            value: 0.25,
        }],
        tempo: tempo(),
        regions: vec![Region {
            start_qn: 0.0,
            end_qn: 12.0,
            start_seconds: 0.0,
            end_seconds: seconds_at(&tempo(), 12.0),
        }],
    }
}

#[test]
fn the_stream_round_trips_and_a_longer_element_from_a_later_minor_version_still_reads() {
    let s = song_v1();
    assert_eq!(NotesTimeline::decode(&s.encode()).unwrap(), s);

    // A later minor version appends 8 bytes to every note: a reader steps
    // by the header's size and reads what it knows.
    let bytes = s.encode();
    let header_size = 104;
    let note_size = 48;
    let mut longer = bytes[..header_size].to_vec();
    longer[56 + 4 * 6..56 + 4 * 7].copy_from_slice(&56u32.to_ne_bytes()); // note_size
    for i in 0..s.notes.len() {
        let at = header_size + i * note_size;
        longer.extend_from_slice(&bytes[at..at + note_size]);
        longer.extend_from_slice(&[0xAB; 8]);
    }
    longer.extend_from_slice(&bytes[header_size + s.notes.len() * note_size..]);
    assert_eq!(NotesTimeline::decode(&longer).unwrap(), s);

    assert!(NotesTimeline::decode(b"not a stream at all").is_err());
    assert!(NotesTimeline::decode(&bytes[..bytes.len() - 3]).is_err(), "cut short");
}

#[test]
fn a_range_holds_what_sounds_in_it_and_the_controllers_set_before_it() {
    let r = song().range(2.5, 4.5);
    let keys: Vec<u8> = r.notes.iter().map(|n| n.key).collect();
    // 48 (1.0–3.1) and 62 (2.0–4.1) started before and still sound; 65
    // starts inside; 60 ended at 2.1; 67 is after.
    assert_eq!(keys, [48, 62, 65]);
    // CC58 and the latest CC1 before 2.5 come in at their own positions,
    // then the bend inside; CC1 at 5.0 is after.
    let ctrls: Vec<(f64, Control)> = r.ctrls.iter().map(|c| (c.qn, c.control)).collect();
    assert_eq!(
        ctrls,
        [
            (0.0, Control::Cc { controller: 58, value: 2 }),
            (1.5, Control::Cc { controller: 1, value: 96 }),
            (3.0, Control::PitchBend(8_704)),
        ]
    );
    // The expression on note 65 follows it to its index in the read.
    assert_eq!(r.expressions.len(), 1);
    assert_eq!(r.notes[r.expressions[0].note_index as usize].key, 65);
    assert_eq!(r.tempo, tempo(), "the whole map, always");
    assert_eq!((r.from_qn, r.to_qn), (2.5, 4.5));
}

#[test]
fn seconds_follow_the_tempo_map_through_a_ramp_and_back() {
    let t = tempo();
    assert_eq!(seconds_at(&t, 2.0), 1.0);
    assert_eq!(seconds_at(&t, 4.0), 2.0);
    // In a ramp from 120 to 60 the second half of the ramp is slower.
    let mid = seconds_at(&t, 6.0) - seconds_at(&t, 4.0);
    let end = seconds_at(&t, 8.0) - seconds_at(&t, 6.0);
    assert!(end > mid && mid > 1.0, "{mid} {end}");
    assert!(
        (seconds_at(&t, 8.0) - t[2].seconds).abs() < 1e-12,
        "the ramp lands on the next anchor"
    );
    assert_eq!(seconds_at(&t, 10.0), t[2].seconds + 2.0, "60 bpm after");
    for qn in [0.0, 1.25, 4.0, 5.5, 7.999, 8.0, 11.0] {
        assert!((qn_at(&t, seconds_at(&t, qn)) - qn).abs() < 1e-9, "{qn}");
    }
    assert_eq!(seconds_at(&[], 4.0), 2.0, "empty: 120 bpm");
}

#[test]
fn the_changed_range_is_what_an_edit_touched() {
    let a = song();
    assert_eq!(a.changed_range(&a.clone()), None);

    let mut moved = a.clone();
    moved.notes[2] = note(2.0, 3.0, 0, 63, 30); // 62 → 63, shorter
    assert_eq!(a.changed_range(&moved), Some((2.0, 4.1)));

    let mut cc_edit = a.clone();
    cc_edit.ctrls[4] = cc(5.0, 0, 1, 41);
    assert_eq!(a.changed_range(&cc_edit), Some((5.0, 5.0)));

    let mut faster = a.clone();
    faster.tempo[1].bpm = 130.0;
    assert_eq!(a.changed_range(&faster), Some((4.0, f64::INFINITY)), "every later position moved");

    let mut unlooped = a.clone();
    unlooped.loop_qn = None;
    assert_eq!(a.changed_range(&unlooped), Some((f64::NEG_INFINITY, f64::INFINITY)));
}

// ── Across the ABI ───────────────────────────────────────────────────────

struct Track {
    revision: AtomicU64,
    timeline: Mutex<Option<NotesTimeline>>,
    claimed: AtomicBool,
}

impl HostTimelineNotes for Track {
    fn revision(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }
    fn read(&self, range: ReadRange) -> Option<NotesTimeline> {
        let t = self.timeline.lock().unwrap().clone()?;
        Some(match range {
            ReadRange::Qn(a, b) => t.range(a, b),
            ReadRange::Seconds(a, b) => t.range(qn_at(&t.tempo, a), qn_at(&t.tempo, b)),
        })
    }
    fn set_playback_claimed(&self, claimed: bool) -> bool {
        self.claimed.store(claimed, Ordering::Release);
        true
    }
}

struct ByHostData;
impl HostTimelineNotesLookup for ByHostData {
    unsafe fn lookup(host: *const clap_host) -> Option<Arc<dyn HostTimelineNotes>> {
        let data = unsafe { (*host).host_data }.cast::<Arc<dyn HostTimelineNotes>>();
        (!data.is_null()).then(|| unsafe { (*data).clone() })
    }
}

unsafe extern "C" fn host_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
    let id = unsafe { CStr::from_ptr(id) };
    if id == FTS_EXT_TIMELINE_NOTES_2 {
        HostTimelineNotes2Vtable::<ByHostData>::as_ptr()
    } else if id == FTS_EXT_TIMELINE_NOTES {
        HostTimelineNotesVtable::<ByHostData>::as_ptr()
    } else {
        std::ptr::null()
    }
}

/// A host that offers version 1 only.
unsafe extern "C" fn host_extension_v1(_host: *const clap_host, id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == FTS_EXT_TIMELINE_NOTES {
        HostTimelineNotesVtable::<ByHostData>::as_ptr()
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn noop(_host: *const clap_host) {}

#[test]
fn a_plug_in_reads_ranges_in_either_time_base_and_claims_playback() {
    let track = Arc::new(Track {
        revision: AtomicU64::new(7),
        timeline: Mutex::new(Some(song())),
        claimed: AtomicBool::new(false),
    });
    let mut shared: Arc<dyn HostTimelineNotes> = track.clone();
    let host = clap_host {
        clap_version: CLAP_VERSION,
        host_data: std::ptr::from_mut(&mut shared).cast(),
        name: c"test".as_ptr(),
        vendor: c"test".as_ptr(),
        url: c"".as_ptr(),
        version: c"0".as_ptr(),
        get_extension: Some(host_extension),
        request_restart: Some(noop),
        request_process: Some(noop),
        request_callback: Some(noop),
    };
    let client = unsafe { HostTimelineNotesClient::query(&host) }.expect("offered");
    // The revision from another thread, as an audio thread may.
    let raw = client;
    assert_eq!(std::thread::spawn(move || raw.revision()).join().unwrap(), 7);

    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap(), song());
    let by_qn = client.read(ReadRange::Qn(2.5, 4.5)).unwrap();
    let by_seconds = client.read(ReadRange::Seconds(1.25, seconds_at(&tempo(), 4.5))).unwrap();
    assert_eq!(by_qn.notes, by_seconds.notes);
    assert!((by_seconds.from_qn - 2.5).abs() < 1e-9);

    assert!(client.set_playback_claimed(true));
    assert!(track.claimed.load(Ordering::Acquire));

    *track.timeline.lock().unwrap() = None;
    assert!(client.read(ReadRange::Qn(0.0, 1.0)).is_err(), "no timeline: no read");
}

struct Told(Mutex<Vec<(u64, f64, f64)>>);
impl PluginTimelineNotes for Told {
    fn changed(&self, revision: u64, from_qn: f64, to_qn: f64) {
        self.0.lock().unwrap().push((revision, from_qn, to_qn));
    }
}

struct ByPluginData;
impl PluginTimelineNotesLookup for ByPluginData {
    unsafe fn lookup(plugin: *const clap_plugin) -> Option<Arc<dyn PluginTimelineNotes>> {
        let data = unsafe { (*plugin).plugin_data }.cast::<Arc<dyn PluginTimelineNotes>>();
        (!data.is_null()).then(|| unsafe { (*data).clone() })
    }
}

unsafe extern "C" fn plugin_extension(_plugin: *const clap_plugin, id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == FTS_EXT_TIMELINE_NOTES {
        PluginTimelineNotesVtable::<ByPluginData>::as_ptr()
    } else {
        std::ptr::null()
    }
}

#[test]
fn the_host_tells_the_plug_in_which_range_changed() {
    let told = Arc::new(Told(Mutex::new(Vec::new())));
    let mut shared: Arc<dyn PluginTimelineNotes> = told.clone();
    let descriptor: clap_plugin_descriptor = unsafe { std::mem::zeroed() };
    let plugin = clap_plugin {
        desc: &descriptor,
        plugin_data: std::ptr::from_mut(&mut shared).cast(),
        init: None,
        destroy: None,
        activate: None,
        deactivate: None,
        start_processing: None,
        stop_processing: None,
        reset: None,
        process: None,
        get_extension: Some(plugin_extension),
        on_main_thread: None,
    };
    let client = unsafe { PluginTimelineNotesClient::query(&plugin) }.expect("the plug-in has its side");
    client.changed(8, 2.0, 4.1);
    client.changed(9, 4.0, f64::INFINITY);
    assert_eq!(*told.0.lock().unwrap(), [(8, 2.0, 4.1), (9, 4.0, f64::INFINITY)]);
}

#[test]
fn version_2_carries_each_notes_articulation_and_version_1_readers_step_over_it() {
    let s = song();
    let two = s.encode_version(2);
    assert_eq!(NotesTimeline::decode(&two).unwrap(), s, "version 2 round-trips its articulations");
    // A version 1 reader: the same bytes read as version 1 (its magic) step
    // over the longer header and notes and stop before the names.
    let mut as_one = two.clone();
    as_one[..4].copy_from_slice(&0x314E_5446u32.to_ne_bytes());
    assert_eq!(NotesTimeline::decode(&as_one).unwrap(), song_v1());
    // A name past the record's 63 bytes is cut at a character's edge.
    let mut long = song();
    long.articulations = vec!["é".repeat(40)];
    let read = NotesTimeline::decode(&long.encode_version(2)).unwrap();
    assert_eq!(read.articulations[0], "é".repeat(31));
}

#[test]
fn a_plug_in_takes_version_2_when_offered_and_version_1_otherwise() {
    let track = Arc::new(Track {
        revision: AtomicU64::new(7),
        timeline: Mutex::new(Some(song())),
        claimed: AtomicBool::new(false),
    });
    let mut shared: Arc<dyn HostTimelineNotes> = track.clone();
    let make = |get: unsafe extern "C" fn(*const clap_host, *const c_char) -> *const c_void, data: *mut c_void| clap_host {
        clap_version: CLAP_VERSION,
        host_data: data,
        name: c"test".as_ptr(),
        vendor: c"test".as_ptr(),
        url: c"".as_ptr(),
        version: c"0".as_ptr(),
        get_extension: Some(get),
        request_restart: Some(noop),
        request_process: Some(noop),
        request_callback: Some(noop),
    };
    let data = std::ptr::from_mut(&mut shared).cast();
    let both = make(host_extension, data);
    let client = unsafe { HostTimelineNotesClient::query(&both) }.unwrap();
    assert_eq!(client.version(), 2);
    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap(), song());
    let older = make(host_extension_v1, data);
    let client = unsafe { HostTimelineNotesClient::query(&older) }.unwrap();
    assert_eq!(client.version(), 1);
    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap(), song_v1());
}

// ── REAPER: the same table, through an extension's function ──────────────

/// REAPER's `reaper_plugin_info_t`, holding only `GetFunc`.
struct Reaper(crate::timeline_notes::reaper_plugin_info);
// SAFETY: plain function pointers and nulls, read only.
unsafe impl Sync for Reaper {}

/// What the REAPER extension registers: the table for the plug-in's host.
unsafe extern "C" fn for_clap(_host: *const clap_host, version: u32) -> *const crate::timeline_notes::fts_host_timeline_notes {
    match version {
        2 => HostTimelineNotes2Vtable::<ByHostData>::as_ptr().cast(),
        1 => HostTimelineNotesVtable::<ByHostData>::as_ptr().cast(),
        _ => std::ptr::null(),
    }
}

unsafe extern "C" fn get_func(name: *const c_char) -> *mut c_void {
    if unsafe { CStr::from_ptr(name) } == crate::timeline_notes::FTS_TIMELINE_NOTES_FOR_CLAP {
        for_clap as *mut c_void
    } else {
        std::ptr::null_mut()
    }
}

unsafe extern "C" fn no_func(_name: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}

static WITH_EXTENSION: Reaper = Reaper(crate::timeline_notes::reaper_plugin_info {
    caller_version: 0x20E,
    hwnd_main: std::ptr::null_mut(),
    register: None,
    get_func: Some(get_func),
});

static WITHOUT_EXTENSION: Reaper = Reaper(crate::timeline_notes::reaper_plugin_info {
    caller_version: 0x20E,
    hwnd_main: std::ptr::null_mut(),
    register: None,
    get_func: Some(no_func),
});

/// REAPER's CLAP host: none of our ids, its API under its own.
unsafe extern "C" fn reaper_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == crate::timeline_notes::REAPER_EXTENSION {
        std::ptr::from_ref(&WITH_EXTENSION.0).cast()
    } else {
        std::ptr::null()
    }
}

unsafe extern "C" fn reaper_without(_host: *const clap_host, id: *const c_char) -> *const c_void {
    if unsafe { CStr::from_ptr(id) } == crate::timeline_notes::REAPER_EXTENSION {
        std::ptr::from_ref(&WITHOUT_EXTENSION.0).cast()
    } else {
        std::ptr::null()
    }
}

/// In REAPER, whose CLAP host answers none of our ids, a plug-in finds the
/// same table through the function the extension registered, and reads it
/// as from any host (version 2 first); without the extension it finds none.
#[test]
fn in_reaper_a_plug_in_finds_the_timeline_through_the_extensions_function() {
    let track = Arc::new(Track {
        revision: AtomicU64::new(3),
        timeline: Mutex::new(Some(song())),
        claimed: AtomicBool::new(false),
    });
    let mut shared: Arc<dyn HostTimelineNotes> = track.clone();
    let data: *mut c_void = std::ptr::from_mut(&mut shared).cast();
    let make = |get: unsafe extern "C" fn(*const clap_host, *const c_char) -> *const c_void| clap_host {
        clap_version: CLAP_VERSION,
        host_data: data,
        name: c"REAPER".as_ptr(),
        vendor: c"Cockos".as_ptr(),
        url: c"".as_ptr(),
        version: c"7.86".as_ptr(),
        get_extension: Some(get),
        request_restart: Some(noop),
        request_process: Some(noop),
        request_callback: Some(noop),
    };
    let reaper = make(reaper_extension);
    let client = unsafe { HostTimelineNotesClient::query(&reaper) }.expect("found through the extension");
    assert_eq!(client.version(), 2);
    assert_eq!(client.revision(), 3);
    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap(), song());
    let bare = make(reaper_without);
    assert!(
        unsafe { HostTimelineNotesClient::query(&bare) }.is_none(),
        "REAPER without the extension: none"
    );
}
