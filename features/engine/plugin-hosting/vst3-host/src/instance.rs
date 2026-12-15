//! One VST3 instance on the host's main thread: its component, audio
//! processor and edit controller, made, connected and kept in step, and
//! every main-thread call VST3 makes of them.

use std::{rc::Rc, sync::Arc};

use parameters::{Normalized, Parameter, ParameterId, Unit};
use plugin_host::{AudioPort, Latency, Ports, State, Tail};
use vst3::{
    ComPtr, ComWrapper, Interface,
    Steinberg::{
        FIDString, FUnknown, IBStream, IPlugView, IPlugViewTrait, IPluginBaseTrait, IPluginFactoryTrait, TUID, kPlatformTypeHWND, kPlatformTypeNSView,
        kPlatformTypeX11EmbedWindowID,
        Vst::{
            BusDirections, BusDirections_, BusInfo, IAudioProcessor, IAudioProcessorTrait, IComponent, IComponentHandler, IComponentTrait, IConnectionPoint,
            IConnectionPointTrait, IEditController, IEditControllerTrait, MediaTypes, MediaTypes_, ParamID, ParameterInfo, ParameterInfo_, ProcessModes_,
            ProcessSetup, SpeakerArr, SpeakerArrangement, String128, SymbolicSampleSizes_,
        },
        kResultOk,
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
    _host: ComWrapper<HostApplication>,
    _handler: ComWrapper<ComponentHandler>,
    /// Its module, kept loaded while it lives.
    _module: Rc<Module>,
}

/// Make an object of class `id` from `module`'s factory, as interface `I`.
fn create<I: Interface>(module: &Module, id: &TUID) -> Option<ComPtr<I>> {
    let mut made = std::ptr::null_mut();
    // SAFETY: a live factory; a class id and an interface id of 16 bytes
    // each; `made` receives one reference, or stays null.
    let said = unsafe { module.factory().createInstance(id.as_ptr() as FIDString, I::IID.as_ptr() as FIDString, &mut made) };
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
            _host: host,
            _handler: handler,
            _module: module,
        };
        let state = made.component_state();
        made.give_controller(&state);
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
        let (component, controller) = (self.component_state(), self.controller_state());
        let mut bytes = Vec::with_capacity(8 + component.len() + controller.len());
        for part in [&component, &controller] {
            bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
            bytes.extend_from_slice(part);
        }
        State(bytes)
    }

    /// Load what [`save`](Self::save) gave.
    pub fn load(&self, state: &State) -> Result<(), String> {
        let (component, controller) = split(&state.0).ok_or("not a VST3 state of this host's")?;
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
        Ok(())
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
        unsafe { self.controller.setParamNormalized(id, value.get()) };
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

    /// Make it ready to process at `rate`, in blocks up to `max_frames`.
    pub fn activate(&self, rate: u32, max_frames: u32) -> Result<(), String> {
        let arrangement = |ports: &[AudioPort]| -> Vec<SpeakerArrangement> {
            ports.iter().map(|port| if port.channels == 1 { SpeakerArr::kMono } else { SpeakerArr::kStereo }).collect()
        };
        let (mut ins, mut outs) = (arrangement(&self.ports.audio_in), arrangement(&self.ports.audio_out));
        // SAFETY: a live processor reading our arrangements, as counted. A
        // refusal keeps its own (it said them as its buses).
        unsafe { self.processor.setBusArrangements(ins.as_mut_ptr(), ins.len() as i32, outs.as_mut_ptr(), outs.len() as i32) };
        let mut setup = ProcessSetup {
            processMode: ProcessModes_::kRealtime as i32,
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
        if unsafe { self.component.setActive(1) } == kResultOk { Ok(()) } else { Err("it wouldn't activate".into()) }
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
fn connect(component: &ComPtr<IComponent>, controller: &ComPtr<IEditController>) -> Option<(ComPtr<IConnectionPoint>, ComPtr<IConnectionPoint>)> {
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
    let name = if title.is_empty() { format!("Parameter {}", info.id) } else { title };
    let mut parameter = Parameter::new(info.id, name, Unit::Number { decimals: 2 }, 0.0, 1.0, info.defaultNormalizedValue.clamp(0.0, 1.0));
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

/// The two parts of a saved state.
fn split(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let part = |from: &[u8]| -> Option<(usize, usize)> {
        let length = u32::from_le_bytes(from.get(..4)?.try_into().ok()?) as usize;
        (from.len() >= 4 + length).then_some((4, 4 + length))
    };
    let (start, end) = part(bytes)?;
    let component = &bytes[start..end];
    let rest = &bytes[end..];
    let (start, end) = part(rest)?;
    Some((component, &rest[start..end]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_saved_state_splits_back_into_its_two_halves() {
        let mut bytes = Vec::new();
        for part in [&b"component"[..], &b"ctl"[..]] {
            bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
            bytes.extend_from_slice(part);
        }
        assert_eq!(split(&bytes), Some((&b"component"[..], &b"ctl"[..])));
        assert_eq!(split(&bytes[..6]), None, "cut short");
    }
}
