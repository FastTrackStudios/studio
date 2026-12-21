//! The whole path across the C ABI, against a REAPER in memory: the
//! extension loads and registers its function; a plug-in REAPER hosts finds
//! it through `cockos.reaper_extension` and reads its track's notes as from
//! any host; an edit moves the revision; the claim is refused; a plug-in on
//! the item itself (item FX) reads its take's notes; a plug-in on neither
//! finds none.

use std::collections::BTreeMap;
use std::ffi::{CStr, c_char, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering};

use clap_extensions::timeline_notes::{HostTimelineNotesClient, REAPER_EXTENSION, ReadRange, reaper_plugin_info};
use clap_sys::ext::thread_check::{CLAP_EXT_THREAD_CHECK, clap_host_thread_check};
use clap_sys::host::clap_host;
use clap_sys::version::CLAP_VERSION;

use crate::ReaperPluginEntry;

const TRACK: usize = 0x10;
const PROJECT: usize = 0x20;
const ITEM: usize = 0x30;
const TAKE: usize = 0x40;
/// Ticks a quarter note; 120 bpm.
const PPQ: f64 = 960.0;

/// The take's notes: (start tick, end tick, key, velocity).
static NOTES: Mutex<Vec<(f64, f64, i32, i32)>> = Mutex::new(Vec::new());
static STATE: AtomicI32 = AtomicI32::new(1);
/// What the extension registered, by name.
static REGISTERED: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

fn p(v: usize) -> *mut c_void {
    v as *mut c_void
}

unsafe extern "C" fn context(host: *const clap_host, sel: i32) -> *mut c_void {
    // Where the plug-in sits is what its host's name says.
    let place = unsafe { CStr::from_ptr((*host).name) };
    match sel {
        1 if place == c"on a track" => p(TRACK),
        2 if place == c"on an item" => p(TAKE),
        3 => p(PROJECT),
        _ => std::ptr::null_mut(),
    }
}
unsafe extern "C" fn take_item(take: *mut c_void) -> *mut c_void {
    if take == p(TAKE) { p(ITEM) } else { std::ptr::null_mut() }
}
unsafe extern "C" fn num_items(tr: *mut c_void) -> i32 {
    i32::from(tr == p(TRACK))
}
unsafe extern "C" fn item(_tr: *mut c_void, _i: i32) -> *mut c_void {
    p(ITEM)
}
unsafe extern "C" fn item_value(_item: *mut c_void, name: *const c_char) -> f64 {
    match unsafe { CStr::from_ptr(name) }.to_bytes() {
        b"D_POSITION" => 0.0,
        b"D_LENGTH" => 4.5,
        _ => 0.0,
    }
}
unsafe extern "C" fn active_take(_item: *mut c_void) -> *mut c_void {
    p(TAKE)
}
unsafe extern "C" fn take_value(_take: *mut c_void, _name: *const c_char) -> f64 {
    1.0
}
unsafe extern "C" fn take_source(_take: *mut c_void) -> *mut c_void {
    std::ptr::null_mut()
}
unsafe extern "C" fn source_length(_source: *mut c_void, in_qn: *mut bool) -> f64 {
    unsafe { *in_qn = true };
    0.0
}
unsafe extern "C" fn is_midi(_take: *mut c_void) -> bool {
    true
}
unsafe extern "C" fn count(_take: *mut c_void, notes: *mut i32, ccs: *mut i32, texts: *mut i32) -> i32 {
    unsafe {
        *notes = NOTES.lock().unwrap().len() as i32;
        *ccs = 0;
        *texts = 0;
    }
    0
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn get_note(
    _take: *mut c_void,
    i: i32,
    selected: *mut bool,
    muted: *mut bool,
    start: *mut f64,
    end: *mut f64,
    chan: *mut i32,
    pitch: *mut i32,
    vel: *mut i32,
) -> bool {
    let Some(&(s, e, k, v)) = NOTES.lock().unwrap().get(i as usize) else {
        return false;
    };
    unsafe {
        (*selected, *muted, *start, *end, *chan, *pitch, *vel) = (false, false, s, e, 0, k, v);
    }
    true
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn get_cc(
    _take: *mut c_void,
    _i: i32,
    _s: *mut bool,
    _m: *mut bool,
    _p: *mut f64,
    _cm: *mut i32,
    _c: *mut i32,
    _a: *mut i32,
    _b: *mut i32,
) -> bool {
    false
}
unsafe extern "C" fn ppq_to_qn(_take: *mut c_void, ppq: f64) -> f64 {
    ppq / PPQ
}
unsafe extern "C" fn ppq_to_seconds(_take: *mut c_void, ppq: f64) -> f64 {
    ppq / PPQ / 2.0
}
unsafe extern "C" fn time_to_qn(_proj: *mut c_void, t: f64) -> f64 {
    t * 2.0
}
unsafe extern "C" fn count_markers(_proj: *mut c_void) -> i32 {
    0
}
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn get_marker(
    _proj: *mut c_void,
    _i: i32,
    _t: *mut f64,
    _m: *mut i32,
    _b: *mut f64,
    _bpm: *mut f64,
    _n: *mut i32,
    _d: *mut i32,
    _l: *mut bool,
) -> bool {
    false
}
unsafe extern "C" fn time_signature(_proj: *mut c_void, bpm: *mut f64, bpi: *mut f64) {
    unsafe {
        *bpm = 120.0;
        *bpi = 4.0;
    }
}
unsafe extern "C" fn state_count(_proj: *mut c_void) -> i32 {
    STATE.load(Ordering::Acquire)
}
unsafe extern "C" fn validate(_proj: *mut c_void, ptr: *mut c_void, _kind: *const c_char) -> bool {
    ptr == p(TRACK) || ptr == p(TAKE)
}
unsafe extern "C" fn repeat(_proj: *mut c_void, _val: i32) -> i32 {
    0
}
unsafe extern "C" fn loop_range(_proj: *mut c_void, _set: bool, _is_loop: bool, start: *mut f64, end: *mut f64, _seek: bool) {
    unsafe {
        *start = 0.0;
        *end = 0.0;
    }
}

unsafe extern "C" fn register(name: *const c_char, info: *mut c_void) -> i32 {
    let name = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    REGISTERED.lock().unwrap().insert(name, info as usize);
    1
}

/// REAPER's `GetFunc`, as an extension gets it: its own functions, and what
/// extensions registered as `API_<name>`. Not `clap_get_reaper_context`:
/// REAPER gives that to CLAP plug-ins only ([`plugin_get_func`]).
unsafe extern "C" fn get_func(name: *const c_char) -> *mut c_void {
    let name = unsafe { CStr::from_ptr(name) }.to_bytes();
    let f: usize = match name {
        b"GetTrackNumMediaItems" => num_items as *const () as usize,
        b"GetTrackMediaItem" => item as *const () as usize,
        b"GetMediaItemInfo_Value" => item_value as *const () as usize,
        b"GetActiveTake" => active_take as *const () as usize,
        b"GetMediaItemTakeInfo_Value" => take_value as *const () as usize,
        b"GetMediaItemTake_Source" => take_source as *const () as usize,
        b"GetMediaItemTake_Item" => take_item as *const () as usize,
        b"GetMediaSourceLength" => source_length as *const () as usize,
        b"TakeIsMIDI" => is_midi as *const () as usize,
        b"MIDI_CountEvts" => count as *const () as usize,
        b"MIDI_GetNote" => get_note as *const () as usize,
        b"MIDI_GetCC" => get_cc as *const () as usize,
        b"MIDI_GetProjQNFromPPQPos" => ppq_to_qn as *const () as usize,
        b"MIDI_GetProjTimeFromPPQPos" => ppq_to_seconds as *const () as usize,
        b"TimeMap2_timeToQN" => time_to_qn as *const () as usize,
        b"CountTempoTimeSigMarkers" => count_markers as *const () as usize,
        b"GetTempoTimeSigMarker" => get_marker as *const () as usize,
        b"GetProjectTimeSignature2" => time_signature as *const () as usize,
        b"GetProjectStateChangeCount" => state_count as *const () as usize,
        b"ValidatePtr2" => validate as *const () as usize,
        b"GetSetRepeatEx" => repeat as *const () as usize,
        b"GetSet_LoopTimeRange2" => loop_range as *const () as usize,
        other => {
            let api = format!("API_{}", String::from_utf8_lossy(other));
            REGISTERED.lock().unwrap().get(&api).copied().unwrap_or(0)
        }
    };
    f as *mut c_void
}

/// REAPER's `GetFunc`, as a CLAP plug-in gets it from its host: the same,
/// and `clap_get_reaper_context`.
unsafe extern "C" fn plugin_get_func(name: *const c_char) -> *mut c_void {
    if unsafe { CStr::from_ptr(name) } == c"clap_get_reaper_context" {
        return context as *const () as *mut c_void;
    }
    unsafe { get_func(name) }
}

struct Rec(reaper_plugin_info);
// SAFETY: function pointers and a null, read only.
unsafe impl Sync for Rec {}
/// What REAPER hands the extension at load.
static REC: Rec = Rec(reaper_plugin_info {
    caller_version: 0x20E,
    hwnd_main: std::ptr::null_mut(),
    register: Some(register),
    get_func: Some(get_func),
});
/// What REAPER's CLAP host hands a plug-in for `cockos.reaper_extension`.
static PLUGIN_REC: Rec = Rec(reaper_plugin_info {
    caller_version: 0x20E,
    hwnd_main: std::ptr::null_mut(),
    register: Some(register),
    get_func: Some(plugin_get_func),
});

unsafe extern "C" fn main_thread(_host: *const clap_host) -> bool {
    true
}
struct Check(clap_host_thread_check);
// SAFETY: function pointers, read only.
unsafe impl Sync for Check {}
static CHECK: Check = Check(clap_host_thread_check {
    is_main_thread: Some(main_thread),
    is_audio_thread: Some(main_thread),
});

/// REAPER's CLAP host: none of our ids; its API; its thread check.
unsafe extern "C" fn get_extension(_host: *const clap_host, id: *const c_char) -> *const c_void {
    let id = unsafe { CStr::from_ptr(id) };
    if id == REAPER_EXTENSION {
        std::ptr::from_ref(&PLUGIN_REC.0).cast()
    } else if id == CLAP_EXT_THREAD_CHECK {
        std::ptr::from_ref(&CHECK.0).cast()
    } else {
        std::ptr::null()
    }
}
unsafe extern "C" fn noop(_host: *const clap_host) {}

fn host(name: &'static CStr) -> clap_host {
    clap_host {
        clap_version: CLAP_VERSION,
        host_data: std::ptr::null_mut(),
        name: name.as_ptr(),
        vendor: c"Cockos".as_ptr(),
        url: c"".as_ptr(),
        version: c"7.86".as_ptr(),
        get_extension: Some(get_extension),
        request_restart: Some(noop),
        request_process: Some(noop),
        request_callback: Some(noop),
    }
}

#[test]
fn a_plug_in_in_reaper_reads_its_tracks_notes_through_the_extension() {
    *NOTES.lock().unwrap() = vec![(0.0, 1968.0, 60, 90), (1920.0, 3888.0, 62, 30)];
    // SAFETY: REAPER's load, with its info struct.
    assert_eq!(unsafe { ReaperPluginEntry(std::ptr::null_mut(), &REC.0) }, 1, "loaded");
    assert!(REGISTERED.lock().unwrap().contains_key("API_FTS_TimelineNotesForClap"));

    let plugin = host(c"on a track");
    let client = unsafe { HostTimelineNotesClient::query(&plugin) }.expect("found through REAPER's API");
    assert_eq!(client.version(), 2);
    assert_eq!(client.revision(), 1);
    let read = client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap();
    let notes: Vec<(f64, f64, f64, u8, u8)> = read
        .notes
        .iter()
        .map(|n| (n.start_qn, n.end_qn, n.start_seconds, n.key, n.velocity))
        .collect();
    assert_eq!(notes, vec![(0.0, 2.05, 0.0, 60, 90), (2.0, 4.05, 1.0, 62, 30)]);
    assert_eq!(read.tempo.len(), 1);
    assert!((read.tempo[0].bpm - 120.0).abs() < 1e-12);
    assert!(!client.set_playback_claimed(true), "REAPER keeps sending the items' notes");

    // Nothing changed: the same revision. An edit: the next.
    assert_eq!(client.revision(), 1);
    NOTES.lock().unwrap().push((3840.0, 5808.0, 64, 110));
    STATE.fetch_add(1, Ordering::AcqRel);
    assert_eq!(client.revision(), 2, "the edit moved it");
    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap().notes.len(), 3);
    // An undo-point that didn't touch this track: the same revision.
    STATE.fetch_add(1, Ordering::AcqRel);
    assert_eq!(client.revision(), 2);

    // Item FX: the take's own item.
    let on_item = host(c"on an item");
    let client = unsafe { HostTimelineNotesClient::query(&on_item) }.expect("item FX: its take's timeline");
    assert_eq!(client.read(ReadRange::Qn(f64::NEG_INFINITY, f64::INFINITY)).unwrap().notes.len(), 3);

    let elsewhere = host(c"nowhere");
    assert!(
        unsafe { HostTimelineNotesClient::query(&elsewhere) }.is_none(),
        "neither track nor take: no timeline"
    );
}

static DECLINED: Mutex<Vec<String>> = Mutex::new(Vec::new());
unsafe extern "C" fn register_declined(name: *const c_char, _info: *mut c_void) -> i32 {
    DECLINED
        .lock()
        .unwrap()
        .push(unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned());
    1
}
unsafe extern "C" fn nothing(_name: *const c_char) -> *mut c_void {
    std::ptr::null_mut()
}
static BARE: Rec = Rec(reaper_plugin_info {
    caller_version: 0x20E,
    hwnd_main: std::ptr::null_mut(),
    register: Some(register_declined),
    get_func: Some(nothing),
});

/// A REAPER without a function the extension needs gets one that serves
/// nothing but stays loaded: answering anything but 1 unloads it, and REAPER
/// then crashes on exit.
#[test]
fn a_reaper_without_what_it_needs_keeps_the_extension_loaded_and_serving_nothing() {
    // SAFETY: REAPER's load, with an info struct whose GetFunc finds nothing.
    assert_eq!(unsafe { ReaperPluginEntry(std::ptr::null_mut(), &BARE.0) }, 1);
    assert!(DECLINED.lock().unwrap().is_empty(), "nothing registered");
}
