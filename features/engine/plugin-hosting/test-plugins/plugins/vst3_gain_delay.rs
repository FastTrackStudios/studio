//! FTS Test VST3 Gain Delay: the CLAP Gain Delay's sound as a VST3, built
//! with the `vst3` bindings (MIT OR Apache-2.0), so the VST3 host is tested
//! with nothing installed.
//!
//! - Its stereo input, [`DELAY`] frames late, times Gain (id 0, normalized
//!   over -60 to +12 dB, default 0 dB). Latency and tail [`DELAY`].
//! - Probe (id 1, a switch): instead of sound, each block writes what the
//!   host told it: the left channel is the tempo (negative while stopped),
//!   the right the block's song position in samples; -1 on both with no
//!   `ProcessContext`. What the host's song-position tests read.
//! - Its state: Gain and Probe, two little-endian `f64`s, the same bytes
//!   from the component and the controller. Given one, the controller tells
//!   the host its values changed, as many plug-ins do.
#![allow(non_snake_case)]
// The bindings' enum constants are `c_int` on Windows and `c_uint`
// elsewhere: a cast that's a no-op here is needed there.
#![allow(clippy::unnecessary_cast)]

use std::{
    cell::{Cell, RefCell},
    ffi::{CString, c_char, c_void},
    ptr, slice,
    sync::atomic::{AtomicU64, Ordering},
};

use vst3::{
    Class, ComPtr, ComRef, ComWrapper,
    Steinberg::{Vst::*, *},
    uid,
};

#[path = "../src/sound.rs"]
#[allow(dead_code)]
mod sound;

const DELAY: usize = sound::DELAY as usize;
const NAME: &str = "FTS Test VST3 Gain Delay";
const GAIN: u32 = 0;
const PROBE: u32 = 1;
const LOWEST_DB: f64 = -60.0;
const RANGE_DB: f64 = 72.0;

fn db_of(normalized: f64) -> f64 {
    LOWEST_DB + normalized.clamp(0.0, 1.0) * RANGE_DB
}

fn normalized_of(db: f64) -> f64 {
    ((db - LOWEST_DB) / RANGE_DB).clamp(0.0, 1.0)
}

fn copy_cstring(text: &str, into: &mut [c_char]) {
    let text = CString::new(text).unwrap_or_default();
    let bytes = text.as_bytes_with_nul();
    for (from, to) in bytes.iter().zip(into.iter_mut()) {
        *to = *from as c_char;
    }
    let cut = bytes.len() > into.len();
    if let Some(last) = into.last_mut().filter(|_| cut) {
        *last = 0;
    }
}

fn copy_wstring(text: &str, into: &mut [TChar]) {
    let mut written = 0;
    for (from, to) in text.encode_utf16().zip(into.iter_mut()) {
        *to = from as TChar;
        written += 1;
    }
    if let Some(end) = into.get_mut(written.min(into.len().saturating_sub(1))) {
        *end = 0;
    }
}

/// The values both halves keep: gain and probe, normalized.
fn state_bytes(gain: f64, probe: f64) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[..8].copy_from_slice(&gain.to_le_bytes());
    bytes[8..].copy_from_slice(&probe.to_le_bytes());
    bytes
}

/// Read 16 bytes from `stream`.
///
/// # Safety
///
/// `stream` is the host's stream for this call, or null.
unsafe fn read_state(stream: *mut IBStream) -> Option<(f64, f64)> {
    // SAFETY: the host gives a live stream for the call (or null).
    let stream = unsafe { ComRef::from_raw(stream) }?;
    let mut bytes = [0u8; 16];
    let mut read = 0;
    // SAFETY: `bytes` holds the 16 asked for; `read` is written by the host.
    let said = unsafe { stream.read(bytes.as_mut_ptr().cast(), 16, &mut read) };
    (said == kResultOk && read == 16).then(|| {
        let gain = f64::from_le_bytes(bytes[..8].try_into().expect("eight"));
        let probe = f64::from_le_bytes(bytes[8..].try_into().expect("eight"));
        (gain, probe)
    })
}

/// # Safety
///
/// As [`read_state`].
unsafe fn write_state(stream: *mut IBStream, gain: f64, probe: f64) -> tresult {
    // SAFETY: the host gives a live stream for the call (or null).
    let Some(stream) = (unsafe { ComRef::from_raw(stream) }) else {
        return kInvalidArgument;
    };
    let mut bytes = state_bytes(gain, probe);
    let mut written = 0;
    // SAFETY: `bytes` is 16 bytes long; `written` is written by the host.
    unsafe { stream.write(bytes.as_mut_ptr().cast(), 16, &mut written) }
}

struct Component {
    gain: AtomicU64,
    probe: AtomicU64,
    rings: RefCell<[[f32; DELAY]; 2]>,
    at: Cell<usize>,
}

impl Class for Component {
    type Interfaces = (IComponent, IAudioProcessor, IProcessContextRequirements);
}

impl Component {
    const CID: TUID = uid(0x46545356, 0x33474149, 0x4E44454C, 0x41590001);

    fn new() -> Component {
        Component {
            gain: AtomicU64::new(normalized_of(0.0).to_bits()),
            probe: AtomicU64::new(0f64.to_bits()),
            rings: RefCell::new([[0.0; DELAY]; 2]),
            at: Cell::new(0),
        }
    }

    fn value(&self, id: u32) -> f64 {
        let cell = if id == PROBE { &self.probe } else { &self.gain };
        f64::from_bits(cell.load(Ordering::Relaxed))
    }

    fn set(&self, id: u32, value: f64) {
        let cell = if id == PROBE { &self.probe } else { &self.gain };
        cell.store(value.to_bits(), Ordering::Relaxed);
    }

    /// The block's parameter changes: each one's last point.
    fn take_changes(&self, changes: *mut IParameterChanges) {
        // SAFETY: the host's list for this block, or null.
        let Some(changes) = (unsafe { ComRef::from_raw(changes) }) else {
            return;
        };
        // SAFETY: calls on the host's live list.
        for index in 0..unsafe { changes.getParameterCount() } {
            // SAFETY: `index` is below its count.
            let Some(queue) = (unsafe { ComRef::from_raw(changes.getParameterData(index)) }) else {
                continue;
            };
            // SAFETY: calls on the host's live queue.
            let (id, points) = unsafe { (queue.getParameterId(), queue.getPointCount()) };
            let (mut offset, mut value) = (0, 0.0);
            // SAFETY: the last point is below its count; both outs are ours.
            if points > 0 && unsafe { queue.getPoint(points - 1, &mut offset, &mut value) } == kResultOk {
                self.set(id, value);
            }
        }
    }
}

impl IPluginBaseTrait for Component {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

fn stereo_bus(direction: BusDirections, bus: &mut BusInfo) {
    bus.mediaType = MediaTypes_::kAudio as MediaType;
    bus.direction = direction as BusDirection;
    bus.channelCount = 2;
    copy_wstring(if direction == BusDirections_::kInput { "Input" } else { "Output" }, &mut bus.name);
    bus.busType = BusTypes_::kMain as BusType;
    bus.flags = BusInfo_::BusFlags_::kDefaultActive as u32;
}

impl IComponentTrait for Component {
    unsafe fn getControllerClassId(&self, class_id: *mut TUID) -> tresult {
        // SAFETY: the host's out-parameter.
        unsafe { *class_id = Controller::CID };
        kResultOk
    }

    unsafe fn setIoMode(&self, _: IoMode) -> tresult {
        kResultOk
    }

    unsafe fn getBusCount(&self, media: MediaType, _: BusDirection) -> i32 {
        i32::from(media as MediaTypes == MediaTypes_::kAudio)
    }

    unsafe fn getBusInfo(&self, media: MediaType, direction: BusDirection, index: i32, bus: *mut BusInfo) -> tresult {
        if media as MediaTypes != MediaTypes_::kAudio || index != 0 {
            return kInvalidArgument;
        }
        // SAFETY: the host's out-parameter.
        stereo_bus(direction as BusDirections, unsafe { &mut *bus });
        kResultOk
    }

    unsafe fn getRoutingInfo(&self, _: *mut RoutingInfo, _: *mut RoutingInfo) -> tresult {
        kNotImplemented
    }

    unsafe fn activateBus(&self, _: MediaType, _: BusDirection, _: i32, _: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setActive(&self, _: TBool) -> tresult {
        *self.rings.borrow_mut() = [[0.0; DELAY]; 2];
        self.at.set(0);
        kResultOk
    }

    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        // SAFETY: the host's stream for this call.
        match unsafe { read_state(state) } {
            Some((gain, probe)) => {
                self.set(GAIN, gain);
                self.set(PROBE, probe);
                kResultOk
            }
            None => kResultFalse,
        }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        // SAFETY: the host's stream for this call.
        unsafe { write_state(state, self.value(GAIN), self.value(PROBE)) }
    }
}

impl IAudioProcessorTrait for Component {
    unsafe fn setBusArrangements(&self, inputs: *mut SpeakerArrangement, ins: i32, outputs: *mut SpeakerArrangement, outs: i32) -> tresult {
        // SAFETY: one arrangement each, as counted.
        let stereo = ins == 1 && outs == 1 && unsafe { *inputs == SpeakerArr::kStereo && *outputs == SpeakerArr::kStereo };
        if stereo { kResultTrue } else { kResultFalse }
    }

    unsafe fn getBusArrangement(&self, _: BusDirection, index: i32, arrangement: *mut SpeakerArrangement) -> tresult {
        if index != 0 {
            return kInvalidArgument;
        }
        // SAFETY: the host's out-parameter.
        unsafe { *arrangement = SpeakerArr::kStereo };
        kResultOk
    }

    unsafe fn canProcessSampleSize(&self, size: i32) -> tresult {
        if size as SymbolicSampleSizes == SymbolicSampleSizes_::kSample32 {
            kResultOk
        } else {
            kResultFalse
        }
    }

    unsafe fn getLatencySamples(&self) -> u32 {
        DELAY as u32
    }

    unsafe fn setupProcessing(&self, setup: *mut ProcessSetup) -> tresult {
        // Set up to render offline (VST3's `kOffline`): the probe says so, for
        // a host's tests (its state carries it); otherwise it's left as it is.
        // SAFETY: the host's setup, alive for the call (or null).
        if let Some(setup) = unsafe { setup.as_ref() }
            && setup.processMode == ProcessModes_::kOffline as i32
        {
            self.set(PROBE, 1.0);
        }
        kResultOk
    }

    unsafe fn setProcessing(&self, _: TBool) -> tresult {
        kResultOk
    }

    unsafe fn process(&self, data: *mut ProcessData) -> tresult {
        // SAFETY: the host's block, alive for the call.
        let data = unsafe { &*data };
        self.take_changes(data.inputParameterChanges);
        if data.numInputs < 1 || data.numOutputs < 1 || data.numSamples <= 0 {
            return kResultOk;
        }
        let frames = data.numSamples as usize;
        // SAFETY: one bus each way at least (checked), two channels each
        // (the arrangement it accepted), `frames` samples each.
        let (inputs, outputs) = unsafe {
            let input = &*data.inputs;
            let output = &*data.outputs;
            (
                slice::from_raw_parts(input.__field0.channelBuffers32, input.numChannels as usize),
                slice::from_raw_parts(output.__field0.channelBuffers32, output.numChannels as usize),
            )
        };
        if self.value(PROBE) >= 0.5 {
            // SAFETY: the context is the host's for this block, or null.
            let (tempo, position) = match unsafe { data.processContext.as_ref() } {
                Some(context) => {
                    let playing = context.state & ProcessContext_::StatesAndFlags_::kPlaying as u32 != 0;
                    let tempo = if playing { context.tempo } else { -context.tempo };
                    (tempo as f32, context.projectTimeSamples as f32)
                }
                None => (-1.0, -1.0),
            };
            for (channel, value) in outputs.iter().zip([tempo, position]) {
                // SAFETY: `frames` samples, as the block says.
                unsafe { slice::from_raw_parts_mut(*channel, frames) }.fill(value);
            }
            return kResultOk;
        }
        let factor = sound::gain_factor(db_of(self.value(GAIN)), false);
        let mut rings = self.rings.borrow_mut();
        let start = self.at.get();
        for (channel, ring) in rings.iter_mut().enumerate().take(inputs.len().min(outputs.len())) {
            // SAFETY: `frames` samples each; each sample is read before its
            // output is written, so a host sharing the buffers is fine.
            let (input, output) = unsafe {
                (
                    slice::from_raw_parts(inputs[channel], frames),
                    slice::from_raw_parts_mut(outputs[channel], frames),
                )
            };
            let mut at = start;
            for (from, to) in input.iter().zip(output.iter_mut()) {
                let late = ring[at];
                ring[at] = *from;
                *to = late * factor;
                at = (at + 1) % DELAY;
            }
        }
        self.at.set((start + frames) % DELAY);
        kResultOk
    }

    unsafe fn getTailSamples(&self) -> u32 {
        DELAY as u32
    }
}

impl IProcessContextRequirementsTrait for Component {
    unsafe fn getProcessContextRequirements(&self) -> u32 {
        use IProcessContextRequirements_::Flags_::*;
        (kNeedProjectTimeMusic | kNeedTempo | kNeedTimeSignature | kNeedTransportState) as u32
    }
}

struct Controller {
    gain: Cell<f64>,
    probe: Cell<f64>,
    handler: RefCell<Option<ComPtr<IComponentHandler>>>,
}

impl Class for Controller {
    type Interfaces = (IEditController,);
}

impl Controller {
    const CID: TUID = uid(0x46545356, 0x33474149, 0x4E44454C, 0x41590002);

    fn cell(&self, id: u32) -> Option<&Cell<f64>> {
        match id {
            GAIN => Some(&self.gain),
            PROBE => Some(&self.probe),
            _ => None,
        }
    }

    fn values_changed(&self) {
        if let Some(handler) = &*self.handler.borrow() {
            // SAFETY: the host's live handler, kept until it's taken back.
            unsafe { handler.restartComponent(RestartFlags_::kParamValuesChanged as int32) };
        }
    }
}

impl IPluginBaseTrait for Controller {
    unsafe fn initialize(&self, _: *mut FUnknown) -> tresult {
        kResultOk
    }

    unsafe fn terminate(&self) -> tresult {
        kResultOk
    }
}

impl IEditControllerTrait for Controller {
    unsafe fn setComponentState(&self, state: *mut IBStream) -> tresult {
        // SAFETY: the host's stream for this call.
        match unsafe { read_state(state) } {
            Some((gain, probe)) => {
                self.gain.set(gain);
                self.probe.set(probe);
                self.values_changed();
                kResultOk
            }
            None => kResultFalse,
        }
    }

    /// Its own state: what it holds, which may be ahead of the component's
    /// (a value set and not yet processed).
    unsafe fn setState(&self, state: *mut IBStream) -> tresult {
        // SAFETY: the host's stream for this call.
        match unsafe { read_state(state) } {
            Some((gain, probe)) => {
                self.gain.set(gain);
                self.probe.set(probe);
                self.values_changed();
                kResultOk
            }
            None => kResultFalse,
        }
    }

    unsafe fn getState(&self, state: *mut IBStream) -> tresult {
        // SAFETY: the host's stream for this call.
        unsafe { write_state(state, self.gain.get(), self.probe.get()) }
    }

    unsafe fn getParameterCount(&self) -> i32 {
        2
    }

    unsafe fn getParameterInfo(&self, index: i32, info: *mut ParameterInfo) -> tresult {
        // SAFETY: the host's out-parameter.
        let info = unsafe { &mut *info };
        let (id, title, units, steps, default) = match index {
            0 => (GAIN, "Gain", "dB", 0, normalized_of(0.0)),
            1 => (PROBE, "Probe", "", 1, 0.0),
            _ => return kInvalidArgument,
        };
        info.id = id;
        copy_wstring(title, &mut info.title);
        copy_wstring(title, &mut info.shortTitle);
        copy_wstring(units, &mut info.units);
        info.stepCount = steps;
        info.defaultNormalizedValue = default;
        info.unitId = 0;
        info.flags = ParameterInfo_::ParameterFlags_::kCanAutomate as i32;
        kResultOk
    }

    unsafe fn getParamStringByValue(&self, id: u32, value: f64, string: *mut String128) -> tresult {
        let text = match id {
            GAIN => format!("{:.1} dB", db_of(value)),
            PROBE => (if value >= 0.5 { "On" } else { "Off" }).to_string(),
            _ => return kInvalidArgument,
        };
        // SAFETY: the host's out-parameter.
        copy_wstring(&text, unsafe { &mut *string });
        kResultOk
    }

    unsafe fn getParamValueByString(&self, id: u32, string: *mut TChar, value: *mut f64) -> tresult {
        let mut length = 0;
        // SAFETY: the host's string, zero-terminated.
        while unsafe { *string.add(length) } != 0 {
            length += 1;
        }
        // SAFETY: `length` characters, counted above.
        let text = String::from_utf16_lossy(unsafe { slice::from_raw_parts(string.cast::<u16>(), length) });
        let read = match id {
            GAIN => text.trim().trim_end_matches("dB").trim().parse::<f64>().ok().map(normalized_of),
            PROBE => Some(f64::from(u8::from(text.trim().eq_ignore_ascii_case("on")))),
            _ => None,
        };
        let Some(read) = read else { return kInvalidArgument };
        // SAFETY: the host's out-parameter.
        unsafe { *value = read };
        kResultOk
    }

    unsafe fn normalizedParamToPlain(&self, id: u32, value: f64) -> f64 {
        if id == GAIN { db_of(value) } else { value }
    }

    unsafe fn plainParamToNormalized(&self, id: u32, plain: f64) -> f64 {
        if id == GAIN { normalized_of(plain) } else { plain }
    }

    unsafe fn getParamNormalized(&self, id: u32) -> f64 {
        self.cell(id).map_or(0.0, Cell::get)
    }

    unsafe fn setParamNormalized(&self, id: u32, value: f64) -> tresult {
        let Some(cell) = self.cell(id) else { return kInvalidArgument };
        cell.set(value);
        kResultOk
    }

    unsafe fn setComponentHandler(&self, handler: *mut IComponentHandler) -> tresult {
        // SAFETY: the host's live handler, or null; kept as a reference of our own.
        *self.handler.borrow_mut() = unsafe { ComRef::from_raw(handler) }.map(|handler| handler.to_com_ptr());
        kResultOk
    }

    unsafe fn createView(&self, _: *const c_char) -> *mut IPlugView {
        // With Probe enabled, opening the view simulates one turn of
        // Gain, including the controller's real edit notifications.
        if self.probe.get() >= 0.5
            && let Some(handler) = &*self.handler.borrow()
        {
            let value = normalized_of(-12.0);
            self.gain.set(value);
            // SAFETY: the host's live handler, held through the gesture.
            unsafe {
                handler.beginEdit(GAIN);
                handler.performEdit(GAIN, value);
                handler.endEdit(GAIN);
            }
        }
        ComWrapper::new(View)
            .to_com_ptr::<IPlugView>()
            .map_or(ptr::null_mut(), |view| view.into_raw())
    }
}

/// Its editor: a view that takes any window and draws nothing, as the CLAP
/// test plug-ins' editors open no window.
struct View;

impl Class for View {
    type Interfaces = (IPlugView,);
}

impl IPlugViewTrait for View {
    unsafe fn isPlatformTypeSupported(&self, _: FIDString) -> tresult {
        kResultTrue
    }

    unsafe fn attached(&self, _: *mut c_void, _: FIDString) -> tresult {
        kResultOk
    }

    unsafe fn removed(&self) -> tresult {
        kResultOk
    }

    unsafe fn onWheel(&self, _: f32) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyDown(&self, _: char16, _: int16, _: int16) -> tresult {
        kResultFalse
    }

    unsafe fn onKeyUp(&self, _: char16, _: int16, _: int16) -> tresult {
        kResultFalse
    }

    unsafe fn getSize(&self, size: *mut ViewRect) -> tresult {
        // SAFETY: the host's out-parameter.
        if let Some(size) = unsafe { size.as_mut() } {
            (size.left, size.top, size.right, size.bottom) = (0, 0, 320, 160);
        }
        kResultOk
    }

    unsafe fn onSize(&self, _: *mut ViewRect) -> tresult {
        kResultOk
    }

    unsafe fn onFocus(&self, _: TBool) -> tresult {
        kResultOk
    }

    unsafe fn setFrame(&self, _: *mut IPlugFrame) -> tresult {
        kResultOk
    }

    unsafe fn canResize(&self) -> tresult {
        kResultFalse
    }

    unsafe fn checkSizeConstraint(&self, _: *mut ViewRect) -> tresult {
        kResultOk
    }
}

struct Factory;

impl Class for Factory {
    type Interfaces = (IPluginFactory,);
}

impl IPluginFactoryTrait for Factory {
    unsafe fn getFactoryInfo(&self, info: *mut PFactoryInfo) -> tresult {
        // SAFETY: the host's out-parameter.
        let info = unsafe { &mut *info };
        copy_cstring("FastTrackStudio", &mut info.vendor);
        copy_cstring("https://fasttrackstudio.app", &mut info.url);
        copy_cstring("", &mut info.email);
        info.flags = PFactoryInfo_::FactoryFlags_::kUnicode as int32;
        kResultOk
    }

    unsafe fn countClasses(&self) -> i32 {
        2
    }

    unsafe fn getClassInfo(&self, index: i32, info: *mut PClassInfo) -> tresult {
        let (cid, category) = match index {
            0 => (Component::CID, "Audio Module Class"),
            1 => (Controller::CID, "Component Controller Class"),
            _ => return kInvalidArgument,
        };
        // SAFETY: the host's out-parameter.
        let info = unsafe { &mut *info };
        info.cid = cid;
        info.cardinality = PClassInfo_::ClassCardinality_::kManyInstances as int32;
        copy_cstring(category, &mut info.category);
        copy_cstring(NAME, &mut info.name);
        kResultOk
    }

    unsafe fn createInstance(&self, cid: FIDString, iid: FIDString, made: *mut *mut c_void) -> tresult {
        // SAFETY: the host passes a class id: 16 bytes.
        let object = match unsafe { *(cid as *const TUID) } {
            Component::CID => ComWrapper::new(Component::new()).to_com_ptr::<FUnknown>(),
            Controller::CID => ComWrapper::new(Controller {
                gain: Cell::new(normalized_of(0.0)),
                probe: Cell::new(0.0),
                handler: RefCell::new(None),
            })
            .to_com_ptr::<FUnknown>(),
            _ => return kInvalidArgument,
        };
        let Some(object) = object else { return kNoInterface };
        let pointer = object.as_ptr();
        // SAFETY: a live object of ours; the host's interface id and out.
        unsafe { ((*(*pointer).vtbl).queryInterface)(pointer, iid as *mut TUID, made) }
    }
}

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
extern "system" fn InitDll() -> bool {
    true
}

#[cfg(target_os = "windows")]
#[unsafe(no_mangle)]
extern "system" fn ExitDll() -> bool {
    true
}

/// Refused without its bundle (a `CFBundleRef`), as plug-ins that read
/// their own resources through it refuse.
#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
extern "system" fn BundleEntry(bundle: *mut c_void) -> bool {
    !bundle.is_null()
}

#[cfg(target_os = "macos")]
#[unsafe(no_mangle)]
extern "system" fn BundleExit() -> bool {
    true
}

#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
extern "system" fn ModuleEntry(_: *mut c_void) -> bool {
    true
}

#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
extern "system" fn ModuleExit() -> bool {
    true
}

/// The module's one entry point: its factory.
#[unsafe(no_mangle)]
extern "system" fn GetPluginFactory() -> *mut IPluginFactory {
    ComWrapper::new(Factory)
        .to_com_ptr::<IPluginFactory>()
        .map_or(ptr::null_mut(), |factory| factory.into_raw())
}
