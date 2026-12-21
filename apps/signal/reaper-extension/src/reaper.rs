//! The REAPER API functions the extension calls, fetched once with
//! `GetFunc` (`reaper_plugin_functions.h` for each signature). Every one is
//! main-thread only.

use std::ffi::{CStr, c_char, c_void};

/// `MediaTrack*`, `MediaItem*`, `MediaItem_Take*`, `ReaProject*`: opaque.
pub type Ptr = *mut c_void;

/// `clap_get_reaper_context(host, sel)`: `sel` 1 the track, 3 the project
/// (`reaper_plugin.h`, REAPER 6.80+). REAPER hands it to CLAP plug-ins only,
/// through the API their host gives them, not to extensions: see
/// [`context_of`].
pub type ClapGetReaperContext = unsafe extern "C" fn(host: *const clap_sys::host::clap_host, sel: i32) -> Ptr;

/// `clap_get_reaper_context` for the plug-in whose host this is: from the
/// REAPER API its host hands it (`cockos.reaper_extension`).
///
/// # Safety
///
/// `host` is a live `clap_host` REAPER made.
#[must_use]
pub unsafe fn context_of(host: *const clap_sys::host::clap_host) -> Option<ClapGetReaperContext> {
    use clap_extensions::timeline_notes::{REAPER_EXTENSION, reaper_plugin_info};
    // SAFETY: the caller's contract.
    let get = unsafe { (*host).get_extension }?;
    // SAFETY: as above; the id is NUL-terminated.
    let rec = unsafe { get(host, REAPER_EXTENSION.as_ptr()) }.cast::<reaper_plugin_info>();
    if rec.is_null() {
        return None;
    }
    // SAFETY: REAPER's struct; `GetFunc` with a NUL-terminated name.
    let f = unsafe { ((*rec).get_func?)(c"clap_get_reaper_context".as_ptr()) };
    // SAFETY: the function REAPER documents under this name.
    (!f.is_null()).then(|| unsafe { std::mem::transmute::<*mut c_void, ClapGetReaperContext>(f) })
}

/// The functions, as REAPER's `GetFunc` returns them.
#[allow(non_snake_case, clippy::struct_field_names)]
#[derive(Clone, Copy)]
pub struct Api {
    pub GetTrackNumMediaItems: unsafe extern "C" fn(tr: Ptr) -> i32,
    pub GetTrackMediaItem: unsafe extern "C" fn(tr: Ptr, itemidx: i32) -> Ptr,
    pub GetMediaItemInfo_Value: unsafe extern "C" fn(item: Ptr, parmname: *const c_char) -> f64,
    pub GetActiveTake: unsafe extern "C" fn(item: Ptr) -> Ptr,
    pub GetMediaItemTakeInfo_Value: unsafe extern "C" fn(take: Ptr, parmname: *const c_char) -> f64,
    pub GetMediaItemTake_Source: unsafe extern "C" fn(take: Ptr) -> Ptr,
    pub GetMediaItemTake_Item: unsafe extern "C" fn(take: Ptr) -> Ptr,
    /// The source's length: in QN when `length_is_qn` comes back true (MIDI),
    /// else in seconds.
    pub GetMediaSourceLength: unsafe extern "C" fn(source: Ptr, length_is_qn: *mut bool) -> f64,
    pub TakeIsMIDI: unsafe extern "C" fn(take: Ptr) -> bool,
    pub MIDI_CountEvts: unsafe extern "C" fn(take: Ptr, notecnt: *mut i32, ccevtcnt: *mut i32, textsyxevtcnt: *mut i32) -> i32,
    #[allow(clippy::type_complexity)]
    pub MIDI_GetNote: unsafe extern "C" fn(
        take: Ptr,
        noteidx: i32,
        selected: *mut bool,
        muted: *mut bool,
        startppqpos: *mut f64,
        endppqpos: *mut f64,
        chan: *mut i32,
        pitch: *mut i32,
        vel: *mut i32,
    ) -> bool,
    #[allow(clippy::type_complexity)]
    pub MIDI_GetCC: unsafe extern "C" fn(
        take: Ptr,
        ccidx: i32,
        selected: *mut bool,
        muted: *mut bool,
        ppqpos: *mut f64,
        chanmsg: *mut i32,
        chan: *mut i32,
        msg2: *mut i32,
        msg3: *mut i32,
    ) -> bool,
    pub MIDI_GetProjQNFromPPQPos: unsafe extern "C" fn(take: Ptr, ppqpos: f64) -> f64,
    pub MIDI_GetProjTimeFromPPQPos: unsafe extern "C" fn(take: Ptr, ppqpos: f64) -> f64,
    pub TimeMap2_timeToQN: unsafe extern "C" fn(proj: Ptr, tpos: f64) -> f64,
    pub CountTempoTimeSigMarkers: unsafe extern "C" fn(proj: Ptr) -> i32,
    #[allow(clippy::type_complexity)]
    pub GetTempoTimeSigMarker: unsafe extern "C" fn(
        proj: Ptr,
        ptidx: i32,
        timepos: *mut f64,
        measurepos: *mut i32,
        beatpos: *mut f64,
        bpm: *mut f64,
        timesig_num: *mut i32,
        timesig_denom: *mut i32,
        lineartempo: *mut bool,
    ) -> bool,
    pub GetProjectTimeSignature2: unsafe extern "C" fn(proj: Ptr, bpm: *mut f64, bpi: *mut f64),
    pub GetProjectStateChangeCount: unsafe extern "C" fn(proj: Ptr) -> i32,
    pub ValidatePtr2: unsafe extern "C" fn(proj: Ptr, pointer: Ptr, ctypename: *const c_char) -> bool,
    pub GetSetRepeatEx: unsafe extern "C" fn(proj: Ptr, val: i32) -> i32,
    pub GetSet_LoopTimeRange2:
        unsafe extern "C" fn(proj: Ptr, is_set: bool, is_loop: bool, start: *mut f64, end: *mut f64, allowautoseek: bool),
}

impl Api {
    /// Every function from `get_func`, or `None` when REAPER lacks one.
    ///
    /// # Safety
    ///
    /// `get_func` is REAPER's `GetFunc`; each name's function has the
    /// signature its field declares.
    #[must_use]
    pub unsafe fn load(get_func: unsafe extern "C" fn(name: *const c_char) -> *mut c_void) -> Option<Self> {
        macro_rules! func {
            ($name:literal) => {{
                let name: &CStr = $name;
                // SAFETY: REAPER's `GetFunc`; the name is NUL-terminated.
                let f = unsafe { get_func(name.as_ptr()) };
                if f.is_null() {
                    return None;
                }
                // SAFETY: the caller's contract: this name's signature.
                unsafe { as_fn(f) }
            }};
        }
        Some(Self {
            GetTrackNumMediaItems: func!(c"GetTrackNumMediaItems"),
            GetTrackMediaItem: func!(c"GetTrackMediaItem"),
            GetMediaItemInfo_Value: func!(c"GetMediaItemInfo_Value"),
            GetActiveTake: func!(c"GetActiveTake"),
            GetMediaItemTakeInfo_Value: func!(c"GetMediaItemTakeInfo_Value"),
            GetMediaItemTake_Source: func!(c"GetMediaItemTake_Source"),
            GetMediaItemTake_Item: func!(c"GetMediaItemTake_Item"),
            GetMediaSourceLength: func!(c"GetMediaSourceLength"),
            TakeIsMIDI: func!(c"TakeIsMIDI"),
            MIDI_CountEvts: func!(c"MIDI_CountEvts"),
            MIDI_GetNote: func!(c"MIDI_GetNote"),
            MIDI_GetCC: func!(c"MIDI_GetCC"),
            MIDI_GetProjQNFromPPQPos: func!(c"MIDI_GetProjQNFromPPQPos"),
            MIDI_GetProjTimeFromPPQPos: func!(c"MIDI_GetProjTimeFromPPQPos"),
            TimeMap2_timeToQN: func!(c"TimeMap2_timeToQN"),
            CountTempoTimeSigMarkers: func!(c"CountTempoTimeSigMarkers"),
            GetTempoTimeSigMarker: func!(c"GetTempoTimeSigMarker"),
            GetProjectTimeSignature2: func!(c"GetProjectTimeSignature2"),
            GetProjectStateChangeCount: func!(c"GetProjectStateChangeCount"),
            ValidatePtr2: func!(c"ValidatePtr2"),
            GetSetRepeatEx: func!(c"GetSetRepeatEx"),
            GetSet_LoopTimeRange2: func!(c"GetSet_LoopTimeRange2"),
        })
    }
}

/// The function pointer `f` is, as `F`.
///
/// # Safety
///
/// `F` is the `extern "C"` function pointer type of what `f` points to.
unsafe fn as_fn<F: Copy>(f: *mut c_void) -> F {
    const { assert!(size_of::<F>() == size_of::<*mut c_void>(), "a function pointer") };
    // SAFETY: the caller's contract; the sizes are equal (above).
    unsafe { std::mem::transmute_copy::<*mut c_void, F>(&f) }
}
