//! One VST3 instance on the host's main thread: its component, audio
//! processor and edit controller, made, connected and kept in step, and
//! every main-thread call VST3 makes of them.

use std::{rc::Rc, sync::Arc};

use parameters::{Normalized, Parameter, ParameterId, Unit};
use plugin_host::{AudioPort, Latency, Ports, State, Tail};
use vst3::{
    ComPtr, ComWrapper, Interface,
    Steinberg::{
        FIDString, FUnknown, IBStream, IPlugView, IPlugViewTrait, IPluginBaseTrait, IPluginFactoryTrait, TUID,
        Vst::{
            BusDirections, BusDirections_, BusInfo, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentTrait,
            IConnectionPoint, IConnectionPointTrait, IEditController, IEditControllerTrait, IMidiMapping, IMidiMappingTrait, MediaTypes,
            MediaTypes_, ParamID, ParameterInfo, ParameterInfo_, ProcessModes_, ProcessSetup, SpeakerArr, SpeakerArrangement, String128,
            SymbolicSampleSizes_,
        },
        kPlatformTypeHWND, kPlatformTypeNSView, kPlatformTypeX11EmbedWindowID, kResultOk,
    },
};

use crate::{
    module::Module,
    objects::{ComponentHandler, HostApplication, Stream, Told},
};

/// One instance's objects. Dropped on the main thread: disconnected and
/// terminated there, before its module.
pub(crate) struct Made {
    pub component: ComPtr<IComponent>,
    pub processor: ComPtr<IAudioProcessor>,
    pub controller: ComPtr<IEditController>,
    /// The controller is an object of its own (not the component).
    separate: bool,
    connected: Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)>,
    pub told: Arc<Told>,
    pub parameters: Vec<(ParamID, Parameter)>,
    pub ports: Ports,
    /// The buses' arrangements it was given in and out, once it's run wider
    /// than it came ([`Made::set_main_channels`]); stereo (mono for a mono
    /// bus) else.
    arrangements: Option<(Vec<SpeakerArrangement>, Vec<SpeakerArrangement>)>,
    _host: ComWrapper<HostApplication>,
    _handler: ComWrapper<ComponentHandler>,
    /// Its module, kept loaded while it lives.
    _module: Rc<Module>,
    /// Set up for `kOffline` processing (the host's [`Setup::offline`](crate::Setup::offline),
    /// or what the instance was told since).
    pub offline: bool,
}

/// Make an object of class `id` from `module`'s factory, as interface `I`.
fn create<I: Interface>(module: &Module, id: &TUID) -> Option<ComPtr<I>> {
    let mut made = std::ptr::null_mut();
    // SAFETY: a live factory; a class id and an interface id of 16 bytes
    // each; `made` receives one reference, or stays null.
    let said = unsafe {
        module
            .factory()
            .createInstance(id.as_ptr() as FIDString, I::IID.as_ptr() as FIDString, &mut made)
    };
    // SAFETY: on success `made` is an `I` the factory gave us.
    (said == kResultOk).then(|| unsafe { ComPtr::from_raw(made.cast::<I>()) }).flatten()
}

impl Made {
    /// Class `id` of `module`, initialised, its controller made and joined
    /// to it, the controller given the component's state.
    pub fn new(module: Rc<Module>, id: &TUID) -> Result<Made, String> {
        let host = ComWrapper::new(HostApplication);
        let context = host.to_com_ptr::<FUnknown>().ok_or("the host's own object")?;
        let component = create::<IComponent>(&module, id).ok_or("its factory made no component")?;
        // SAFETY: a live component, given our host for its life.
        if unsafe { component.initialize(context.as_ptr()) } != kResultOk {
            return Err("its component didn't initialise".into());
        }
        let processor = component.cast::<IAudioProcessor>().ok_or("its component processes no audio")?;
        let (controller, separate) = match component.cast::<IEditController>() {
            Some(single) => (single, false),
            None => (controller_of(&module, &component, &context)?, true),
        };
        let told = Arc::new(Told::default());
        let handler = ComWrapper::new(ComponentHandler(Arc::clone(&told)));
        let handing = handler.to_com_ptr::<IComponentHandler>().ok_or("the host's own handler")?;
        // SAFETY: a live controller; the handler lives as long as it (kept in `Made`).
        unsafe { controller.setComponentHandler(handing.as_ptr()) };
        let connected = separate.then(|| connect(&component, &controller)).flatten();
        let ports = ports_of(&component);
        let mut made = Made {
            component,
            processor,
            controller,
            separate,
            connected,
            told,
            parameters: Vec::new(),
            ports,
            arrangements: None,
            _host: host,
            _handler: handler,
            _module: module,
            offline: false,
        };
        let state = made.component_state();
        made.told.while_giving(|| made.give_controller(&state));
        made.parameters = made.list_parameters();
        Ok(made)
    }

    fn component_state(&self) -> Vec<u8> {
        let stream = ComWrapper::new(Stream::default());
        if let Some(writing) = stream.to_com_ptr::<IBStream>() {
            // SAFETY: a live component writing into our stream.
            unsafe { self.component.getState(writing.as_ptr()) };
        }
        drop_wrapper(stream)
    }

    fn controller_state(&self) -> Vec<u8> {
        let stream = ComWrapper::new(Stream::default());
        if let Some(writing) = stream.to_com_ptr::<IBStream>() {
            // SAFETY: a live controller writing into our stream.
            unsafe { self.controller.getState(writing.as_ptr()) };
        }
        drop_wrapper(stream)
    }

    /// The component's state, told to the controller.
    fn give_controller(&self, component_state: &[u8]) {
        let stream = ComWrapper::new(Stream::of(component_state));
        if let Some(reading) = stream.to_com_ptr::<IBStream>() {
            // SAFETY: a live controller reading our stream.
            unsafe { self.controller.setComponentState(reading.as_ptr()) };
        }
    }

    /// Its state: the component's bytes and the controller's, each with
    /// its length first.
    pub fn save(&self) -> State {
        // Snapshot before getState. Even if the next block lands during
        // that call, a stopped edit cannot fall between the two reads.
        let pending = self.told.pending();
        let mut state = State::vst3(&self.component_state(), &self.controller_state());
        if !pending.is_empty() {
            // Outside both opaque streams. Older readers ignore this tail.
            state.0.extend_from_slice(b"FTSEdit1");
            for (id, value) in pending {
                state.0.extend_from_slice(&id.to_le_bytes());
                state.0.extend_from_slice(&value.to_le_bytes());
            }
        }
        state
    }

    /// Load what [`save`](Self::save) gave.
    pub fn load(&self, state: &State) -> Result<(), String> {
        self.told.while_giving(|| self.give(state))
    }

    fn give(&self, state: &State) -> Result<(), String> {
        let (component, controller) = state.vst3_parts().ok_or("not a VST3 state of this host's")?;
        let mut edits = Vec::new();
        if let Some(bytes) = state.0[8 + component.len() + controller.len()..].strip_prefix(b"FTSEdit1") {
            let entries = bytes.chunks_exact(12);
            if !entries.remainder().is_empty() {
                return Err("incomplete VST3 editor state".into());
            }
            for entry in entries {
                let id = u32::from_le_bytes(entry[..4].try_into().unwrap());
                let value = f64::from_le_bytes(entry[4..].try_into().unwrap());
                if !(0.0..=1.0).contains(&value) {
                    return Err("bad VST3 editor value".into());
                }
                if self.parameters.iter().any(|(key, _)| *key == id) {
                    edits.push((id, value));
                }
            }
        }
        let stream = ComWrapper::new(Stream::of(component));
        let reading = stream.to_com_ptr::<IBStream>().ok_or("a stream")?;
        // SAFETY: a live component reading our stream.
        if unsafe { self.component.setState(reading.as_ptr()) } != kResultOk {
            return Err("its component refused the state".into());
        }
        self.give_controller(component);
        if self.separate && !controller.is_empty() {
            let stream = ComWrapper::new(Stream::of(controller));
            let reading = stream.to_com_ptr::<IBStream>().ok_or("a stream")?;
            // SAFETY: a live controller reading our stream.
            unsafe { self.controller.setState(reading.as_ptr()) };
        }
        for &(id, value) in &edits {
            // SAFETY: live controller, a known parameter and normalized value.
            unsafe { self.controller.setParamNormalized(id, value) };
        }
        self.told.restore(self.values(), edits);
        Ok(())
    }

    pub fn values(&self) -> Vec<(ParamID, f64)> {
        self.parameters.iter().map(|(id, _)| (*id, self.value(*id).get())).collect()
    }

    fn list_parameters(&self) -> Vec<(ParamID, Parameter)> {
        // SAFETY: a live controller.
        let count = unsafe { self.controller.getParameterCount() };
        (0..count)
            .filter_map(|index| {
                // SAFETY: zeroed is a valid `ParameterInfo` (ints, floats, arrays).
                let mut info: ParameterInfo = unsafe { std::mem::zeroed() };
                // SAFETY: a live controller filling our struct; `index` below its count.
                (unsafe { self.controller.getParameterInfo(index, &mut info) } == kResultOk).then(|| (info.id, describe(&info)))
            })
            .collect()
    }

    pub fn value(&self, id: ParamID) -> Normalized {
        // SAFETY: a live controller.
        Normalized::new(unsafe { self.controller.getParamNormalized(id) })
    }

    /// The controller's value: the component hears it with its next block.
    pub fn set_value(&self, id: ParamID, value: Normalized) {
        // SAFETY: a live controller.
        self.told
            .while_giving(|| unsafe { self.controller.setParamNormalized(id, value.get()) });
    }

    pub fn value_text(&self, id: ParamID, value: Normalized) -> Option<String> {
        // SAFETY: zeroed is a valid `String128`.
        let mut text: String128 = unsafe { std::mem::zeroed() };
        // SAFETY: a live controller writing our string.
        (unsafe { self.controller.getParamStringByValue(id, value.get(), &mut text) } == kResultOk).then(|| wide(&text))
    }

    pub fn text_value(&self, id: ParamID, text: &str) -> Option<Normalized> {
        let mut wide: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let mut value = 0.0;
        // SAFETY: a live controller reading our zero-ended string.
        let said = unsafe { self.controller.getParamValueByString(id, wide.as_mut_ptr().cast(), &mut value) };
        (said == kResultOk).then(|| Normalized::new(value))
    }

    /// Run its main input and output `channels` wide, as REAPER runs a
    /// plug-in on a track of that many: its sidechain as wide too where it
    /// takes that, else as it is. Inactive only. Whether it took them; its
    /// ports say them after ([`Made::ports`]).
    pub fn set_main_channels(&mut self, channels: u16) -> bool {
        let main = |ports: &[AudioPort]| ports.iter().position(|port| port.main).or((!ports.is_empty()).then_some(0));
        let Some(main_in) = main(&self.ports.audio_in) else { return false };
        let main_out = main(&self.ports.audio_out);
        let ins = arrangements_of(&self.ports.audio_in);
        let outs = arrangements_of(&self.ports.audio_out);
        for wide in wide_arrangements(channels) {
            for key_too in [true, false] {
                let (mut tried_in, mut tried_out) = (ins.clone(), outs.clone());
                for (bus, arrangement) in tried_in.iter_mut().enumerate() {
                    if bus == main_in || (key_too && self.ports.audio_in[bus].channels > 1) {
                        *arrangement = wide;
                    }
                }
                if let Some(out) = main_out {
                    tried_out[out] = wide;
                }
                if !self.arrange(&mut tried_in, &mut tried_out) {
                    continue;
                }
                let ports = ports_of(&self.component);
                let width = |ports: &[AudioPort], at: Option<usize>| at.and_then(|at| ports.get(at)).map(|port| port.channels);
                if width(&ports.audio_in, Some(main_in)) == Some(channels)
                    && main_out.is_none_or(|_| width(&ports.audio_out, main_out) == Some(channels))
                {
                    self.ports = ports;
                    self.arrangements = Some((tried_in, tried_out));
                    return true;
                }
            }
        }
        // None it took: as it came.
        let (mut ins, mut outs) = (ins, outs);
        self.arrange(&mut ins, &mut outs);
        false
    }

    /// Its buses arranged so: whether it took them.
    fn arrange(&self, ins: &mut [SpeakerArrangement], outs: &mut [SpeakerArrangement]) -> bool {
        // SAFETY: a live processor reading our arrangements, as counted.
        unsafe {
            self.processor
                .setBusArrangements(ins.as_mut_ptr(), ins.len() as i32, outs.as_mut_ptr(), outs.len() as i32)
                == kResultOk
        }
    }

    /// Make it ready to process at `rate`, in blocks up to `max_frames`.
    pub fn activate(&self, rate: u32, max_frames: u32) -> Result<(), String> {
        let (mut ins, mut outs) = self
            .arrangements
            .clone()
            .unwrap_or_else(|| (arrangements_of(&self.ports.audio_in), arrangements_of(&self.ports.audio_out)));
        // A refusal keeps its own (it said them as its buses).
        self.arrange(&mut ins, &mut outs);
        let mut setup = ProcessSetup {
            processMode: if self.offline {
                ProcessModes_::kOffline
            } else {
                ProcessModes_::kRealtime
            } as i32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as i32,
            maxSamplesPerBlock: max_frames as i32,
            sampleRate: f64::from(rate),
        };
        // SAFETY: a live processor reading our setup.
        if unsafe { self.processor.setupProcessing(&mut setup) } != kResultOk {
            return Err("it refused the sample rate or block size".into());
        }
        for (media, direction, count) in [
            (MediaTypes_::kAudio, BusDirections_::kInput, self.ports.audio_in.len()),
            (MediaTypes_::kAudio, BusDirections_::kOutput, self.ports.audio_out.len()),
            (MediaTypes_::kEvent, BusDirections_::kInput, usize::from(self.ports.midi_in)),
        ] {
            for index in 0..count {
                // SAFETY: a live component; a bus it said it has.
                unsafe { self.component.activateBus(media as i32, direction as i32, index as i32, 1) };
            }
        }
        // SAFETY: a live component.
        if unsafe { self.component.setActive(1) } == kResultOk {
            Ok(())
        } else {
            Err("it wouldn't activate".into())
        }
    }

    /// What its MIDI controllers move, as its controller maps them
    /// (`IMidiMapping`): for each channel, each of the 128 controllers,
    /// channel aftertouch (128) and pitch bend (129), the parameter, or
    /// none. Empty when it maps none (a plug-in that hears them as events,
    /// or not at all).
    pub fn midi_mapping(&self) -> crate::audio::MidiMapping {
        let Some(mapping) = self.controller.cast::<IMidiMapping>() else {
            return crate::audio::MidiMapping::default();
        };
        let mut map = crate::audio::MidiMapping::default();
        for channel in 0..16i16 {
            for controller in 0..crate::audio::CONTROLLERS as i16 {
                let mut id: ParamID = 0;
                // SAFETY: a live controller filling our id; bus 0, its only
                // event input in every plug-in that maps.
                if unsafe { mapping.getMidiControllerAssignment(0, channel, controller, &mut id) } == kResultOk {
                    map.set(channel as u8, controller as usize, id);
                }
            }
        }
        map
    }

    /// Its editor's view, if it has one this platform can show.
    pub fn view(&self) -> Option<ComPtr<IPlugView>> {
        // SAFETY: a live controller; the name is VST3's, zero-ended. The
        // view comes with one reference, ours.
        let view = unsafe { ComPtr::from_raw(self.controller.createView(c"editor".as_ptr())) }?;
        let platform = if cfg!(target_os = "windows") {
            kPlatformTypeHWND
        } else if cfg!(target_os = "macos") {
            kPlatformTypeNSView
        } else {
            kPlatformTypeX11EmbedWindowID
        };
        // SAFETY: a live view; a platform type of VST3's.
        (unsafe { view.isPlatformTypeSupported(platform) } == kResultOk).then_some(view)
    }

    pub fn deactivate(&self) {
        // SAFETY: a live component.
        unsafe { self.component.setActive(0) };
    }

    pub fn latency(&self) -> Latency {
        // SAFETY: a live processor.
        Latency(unsafe { self.processor.getLatencySamples() })
    }

    pub fn tail(&self) -> Tail {
        // SAFETY: a live processor.
        match unsafe { self.processor.getTailSamples() } {
            0 => Tail::None,
            u32::MAX => Tail::Infinite,
            frames => Tail::Frames(frames),
        }
    }
}

/// A separate controller: its class from the component, made and
/// initialised.
fn controller_of(module: &Module, component: &ComPtr<IComponent>, context: &ComPtr<FUnknown>) -> Result<ComPtr<IEditController>, String> {
    let mut id: TUID = [0; 16];
    // SAFETY: a live component writing a class id into ours.
    if unsafe { component.getControllerClassId(&mut id) } != kResultOk {
        return Err("it has no edit controller".into());
    }
    let controller = create::<IEditController>(module, &id).ok_or("its factory made no controller")?;
    // SAFETY: a live controller, given our host for its life.
    if unsafe { controller.initialize(context.as_ptr()) } != kResultOk {
        return Err("its controller didn't initialise".into());
    }
    Ok(controller)
}

/// The two halves joined, so they can talk.
fn connect(
    component: &ComPtr<IComponent>,
    controller: &ComPtr<IEditController>,
) -> Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)> {
    let (one, other) = (component.cast::<IConnectionPoint>()?, controller.cast::<IConnectionPoint>()?);
    // SAFETY: two live connection points, kept (in `Made`) until disconnected.
    unsafe {
        one.connect(other.as_ptr());
        other.connect(one.as_ptr());
    }
    Some((one, other))
}

impl Drop for Made {
    fn drop(&mut self) {
        if let Some((one, other)) = self.connected.take() {
            // SAFETY: the pair connected in `connect`.
            unsafe {
                one.disconnect(other.as_ptr());
                other.disconnect(one.as_ptr());
            }
        }
        // SAFETY: live objects, terminated once, before they're released.
        unsafe {
            self.controller.setComponentHandler(std::ptr::null_mut());
            if self.separate {
                self.controller.terminate();
            }
            self.component.terminate();
        }
    }
}

/// Stereo for each bus, mono for a mono one: the arrangement a bus is
/// given unless its main runs wider.
fn arrangements_of(ports: &[AudioPort]) -> Vec<SpeakerArrangement> {
    ports
        .iter()
        .map(|port| {
            if port.channels == 1 {
                SpeakerArr::kMono
            } else {
                SpeakerArr::kStereo
            }
        })
        .collect()
}

/// The arrangements of `channels` speakers to offer, likeliest first:
/// stereo and mono as VST3 names them; four as quadraphonic (L R Ls Rs),
/// then as the first four speakers; any other count as its first speakers.
fn wide_arrangements(channels: u16) -> Vec<SpeakerArrangement> {
    /// VST3's speakers L, R, Ls and Rs (`kQuadro`).
    const QUADRO: SpeakerArrangement = 0b11_0011;
    let first = |count: u16| if count >= 64 { SpeakerArrangement::MAX } else { (1 << count) - 1 };
    match channels {
        1 => vec![SpeakerArr::kMono],
        2 => vec![SpeakerArr::kStereo],
        4 => vec![QUADRO, first(4)],
        count => vec![first(count)],
    }
}

/// Its buses, as ports.
fn ports_of(component: &ComPtr<IComponent>) -> Ports {
    let buses = |media: MediaTypes, direction: BusDirections| -> Vec<AudioPort> {
        // SAFETY: a live component.
        let count = unsafe { component.getBusCount(media as i32, direction as i32) };
        (0..count)
            .filter_map(|index| {
                // SAFETY: zeroed is a valid `BusInfo`.
                let mut info: BusInfo = unsafe { std::mem::zeroed() };
                // SAFETY: a live component filling ours; `index` below its count.
                (unsafe { component.getBusInfo(media as i32, direction as i32, index, &mut info) } == kResultOk).then(|| AudioPort {
                    name: wide(&info.name),
                    channels: info.channelCount.max(0) as u16,
                    main: info.busType == vst3::Steinberg::Vst::BusTypes_::kMain as i32,
                })
            })
            .collect()
    };
    Ports {
        audio_in: buses(MediaTypes_::kAudio, BusDirections_::kInput),
        audio_out: buses(MediaTypes_::kAudio, BusDirections_::kOutput),
        midi_in: !buses(MediaTypes_::kEvent, BusDirections_::kInput).is_empty(),
        midi_out: !buses(MediaTypes_::kEvent, BusDirections_::kOutput).is_empty(),
    }
}

/// A VST3 parameter: its values are VST3's own normalized ones (0 to 1),
/// and the plug-in prints and reads them.
fn describe(info: &ParameterInfo) -> Parameter {
    let title = wide(&info.title);
    let name = if title.is_empty() {
        format!("Parameter {}", info.id)
    } else {
        title
    };
    let mut parameter = Parameter::new(
        info.id,
        name,
        Unit::Number { decimals: 2 },
        0.0,
        1.0,
        info.defaultNormalizedValue.clamp(0.0, 1.0),
    );
    if info.stepCount > 0 {
        parameter = parameter.with_steps(info.stepCount as u32 + 1);
    }
    parameter.automatable = info.flags & ParameterInfo_::ParameterFlags_::kCanAutomate as i32 != 0;
    parameter.own_text = true;
    parameter
}

/// The number a VST3 parameter is known by, from ours.
pub(crate) fn param_id(parameter: &ParameterId) -> Option<ParamID> {
    match parameter {
        ParameterId::Number(id) => Some(*id),
        ParameterId::Name(_) => None,
    }
}

/// Text from a VST3 wide string.
pub(crate) fn wide(text: &[u16]) -> String {
    let end = text.iter().position(|unit| *unit == 0).unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end]).trim().to_string()
}

/// What a plug-in wrote into a stream.
fn drop_wrapper(stream: ComWrapper<Stream>) -> Vec<u8> {
    stream.bytes()
}
