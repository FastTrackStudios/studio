//! The AU host on macOS: components found, instances made and kept, and
//! every non-audio call AudioToolbox has for them.

use std::{
    collections::BTreeMap,
    ffi::c_void,
    ptr::NonNull,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

use objc2_audio_toolbox::{
    AudioComponent, AudioComponentCopyName, AudioComponentDescription, AudioComponentFindNext, AudioComponentGetVersion,
    AudioComponentInstanceDispose, AudioComponentInstanceNew, AudioUnit, AudioUnitGetParameter, AudioUnitGetProperty,
    AudioUnitGetPropertyInfo, AudioUnitInitialize, AudioUnitParameterInfo, AudioUnitParameterOptions, AudioUnitReset,
    AudioUnitSetParameter, AudioUnitSetProperty, AudioUnitUninitialize, kAudioUnitProperty_ClassInfo, kAudioUnitProperty_Latency,
    kAudioUnitProperty_ParameterInfo, kAudioUnitProperty_ParameterList, kAudioUnitProperty_TailTime, kAudioUnitScope_Global,
    kAudioUnitType_Effect, kAudioUnitType_MusicDevice, kAudioUnitType_MusicEffect,
};
use objc2_core_foundation::{
    CFData, CFPropertyList, CFPropertyListCreateData, CFPropertyListCreateWithData, CFPropertyListFormat, CFRetained, CFString,
};
use parameters::{Normalized, Parameter, ParameterId, Unit};
use plugin_host::{
    AudioPort, Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, ParameterChange,
    PluginError, PluginHost, PluginId, Ports, ReloadError, ReloadReport, Reloading, ScanReport, State, Tail,
};

use crate::{
    Setup,
    audio::{self, AuProcessor},
    codes_of, editor, id_text,
};

/// A component instance, ours to dispose of.
pub(crate) struct OwnedUnit(pub AudioUnit);

// SAFETY: an AudioUnit's property and parameter calls may come from any
// thread; its render comes from one thread at a time (the processor's).
unsafe impl Send for OwnedUnit {}
// SAFETY: as above: shared, it's called from several threads, as
// AudioToolbox allows (properties and parameters anywhere, one render
// thread).
unsafe impl Sync for OwnedUnit {}

impl Drop for OwnedUnit {
    fn drop(&mut self) {
        // SAFETY: an instance we made, disposed of once.
        unsafe { AudioComponentInstanceDispose(self.0) };
    }
}

/// An editor open: its token, and its view where one is shown.
struct Editor {
    token: EditorToken,
    showing: Option<editor::Showing>,
}

impl Editor {
    /// Still open: not closed by a person at its window.
    fn open(&self) -> bool {
        !self.showing.as_ref().is_some_and(editor::Showing::closed_by_hand)
    }
}

/// One instance and where it is in its life.
struct Hosted {
    plugin: PluginId,
    /// What its own UI does to its parameters. Dropped (no longer heard)
    /// before the unit (field order).
    listening: Option<crate::listener::Listening>,
    /// Shared with its sound, which renders through it.
    unit: Arc<OwnedUnit>,
    lifecycle: Lifecycle,
    parameters: Vec<(u32, Parameter)>,
    instrument: bool,
    editor: Option<Editor>,
    /// Values for its sound's next block, once the graph has its sound.
    values: Option<rtrb::Producer<(u32, f32)>>,
    /// The last value set of each parameter, as given: an AU holds `f32`s,
    /// so while it holds that value's `f32`, it's read back as given.
    set: BTreeMap<u32, Normalized>,
}

#[derive(Default)]
struct Known {
    found: BTreeMap<PluginId, (Descriptor, AudioComponentDescription)>,
    health: BTreeMap<PluginId, Health>,
    instances: BTreeMap<InstanceId, Hosted>,
    scanned: bool,
}

/// The AU host. A clone is the same host.
#[derive(Clone)]
pub struct AuHost(Arc<Inner>);

struct Inner {
    setup: Setup,
    known: Mutex<Known>,
    next: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Every component of `kind`, any subtype, any maker.
fn components(kind: u32) -> Vec<(AudioComponent, AudioComponentDescription)> {
    let mut wanted = AudioComponentDescription {
        componentType: kind,
        componentSubType: 0,
        componentManufacturer: 0,
        componentFlags: 0,
        componentFlagsMask: 0,
    };
    let mut found = Vec::new();
    let mut after: AudioComponent = std::ptr::null_mut();
    loop {
        // SAFETY: `after` is null or a component the last call gave;
        // `wanted` is ours for the call.
        after = unsafe { AudioComponentFindNext(after, NonNull::from(&mut wanted)) };
        if after.is_null() {
            return found;
        }
        let mut description = wanted;
        // SAFETY: a component AudioToolbox gave, writing into ours.
        if unsafe { objc2_audio_toolbox::AudioComponentGetDescription(after, NonNull::from(&mut description)) } == 0 {
            found.push((after, description));
        }
    }
}

fn name_of(component: AudioComponent) -> String {
    let mut name: *const CFString = std::ptr::null();
    // SAFETY: a live component writing a +1 string (or nothing) into ours.
    if unsafe { AudioComponentCopyName(component, NonNull::from(&mut name)) } != 0 {
        return String::new();
    }
    // SAFETY: the copy is ours to release.
    NonNull::new(name.cast_mut()).map_or_else(String::new, |name| unsafe { CFRetained::from_raw(name) }.to_string())
}

fn describe(component: AudioComponent, description: &AudioComponentDescription) -> Descriptor {
    let full = name_of(component);
    // "Maker: Name", as AudioToolbox gives it.
    let (vendor, name) = full
        .split_once(": ")
        .map_or((String::new(), full.clone()), |(vendor, name)| (vendor.into(), name.into()));
    let mut version = 0;
    // SAFETY: a live component writing into ours.
    unsafe { AudioComponentGetVersion(component, NonNull::from(&mut version)) };
    let instrument = description.componentType == kAudioUnitType_MusicDevice;
    let stereo = |name: &str| AudioPort {
        name: name.into(),
        channels: 2,
        main: true,
    };
    Descriptor {
        id: PluginId::new(
            Format::Au,
            id_text(
                description.componentType,
                description.componentSubType,
                description.componentManufacturer,
            ),
        ),
        name,
        vendor,
        version: format!("{}.{}.{}", version >> 16, (version >> 8) & 0xff, version & 0xff),
        instrument,
        ports: Ports {
            audio_in: if instrument { Vec::new() } else { vec![stereo("in")] },
            audio_out: vec![stereo("out")],
            midi_in: description.componentType != kAudioUnitType_Effect,
            midi_out: false,
        },
        path: None,
        host_extensions: Vec::new(),
    }
}

/// `unit`'s property `id` (global scope), as a plain value of `T`.
fn property<T: Copy>(unit: AudioUnit, id: u32, empty: T) -> Option<T> {
    let mut value = empty;
    let mut size = std::mem::size_of::<T>() as u32;
    // SAFETY: a live unit writing at most `size` bytes into ours.
    let said = unsafe {
        AudioUnitGetProperty(
            unit,
            id,
            kAudioUnitScope_Global,
            0,
            NonNull::from(&mut value).cast(),
            NonNull::from(&mut size),
        )
    };
    (said == 0).then_some(value)
}

fn parameters_of(unit: AudioUnit) -> Vec<(u32, Parameter)> {
    let mut size = 0u32;
    // SAFETY: a live unit telling the list's size.
    if unsafe {
        AudioUnitGetPropertyInfo(
            unit,
            kAudioUnitProperty_ParameterList,
            kAudioUnitScope_Global,
            0,
            &mut size,
            std::ptr::null_mut(),
        )
    } != 0
    {
        return Vec::new();
    }
    let mut ids = vec![0u32; size as usize / 4];
    // SAFETY: a live unit writing `size` bytes into ours, as long.
    let said = unsafe {
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_ParameterList,
            kAudioUnitScope_Global,
            0,
            NonNull::new_unchecked(ids.as_mut_ptr().cast()),
            NonNull::from(&mut size),
        )
    };
    if said != 0 {
        return Vec::new();
    }
    ids.into_iter()
        .filter_map(|id| parameter(unit, id).map(|parameter| (id, parameter)))
        .collect()
}

fn parameter(unit: AudioUnit, id: u32) -> Option<Parameter> {
    // SAFETY: zeroed is a valid `AudioUnitParameterInfo` (plain data and null pointers).
    let mut info: AudioUnitParameterInfo = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<AudioUnitParameterInfo>() as u32;
    // SAFETY: a live unit filling ours; `id` is one of its parameters.
    let said = unsafe {
        AudioUnitGetProperty(
            unit,
            kAudioUnitProperty_ParameterInfo,
            kAudioUnitScope_Global,
            id,
            NonNull::from(&mut info).cast(),
            NonNull::from(&mut size),
        )
    };
    if said != 0 {
        return None;
    }
    let flags = info.flags;
    let name = match NonNull::new(info.cfNameString.cast_mut()) {
        Some(cf) if flags.contains(AudioUnitParameterOptions::Flag_HasCFNameString) => {
            // SAFETY: the unit's string: ours to release when it says so.
            let text = unsafe { cf.as_ref() }.to_string();
            if flags.contains(AudioUnitParameterOptions::Flag_CFNameRelease) {
                // SAFETY: released once, as the flag asks.
                drop(unsafe { CFRetained::from_raw(cf) });
            }
            text
        }
        _ => {
            let bytes: Vec<u8> = info.name.iter().take_while(|byte| **byte != 0).map(|byte| *byte as u8).collect();
            String::from_utf8_lossy(&bytes).into_owned()
        }
    };
    let (min, max) = (
        f64::from(info.minValue.min(info.maxValue)),
        f64::from(info.minValue.max(info.maxValue)),
    );
    if min >= max {
        return None;
    }
    let mut described = Parameter::new(
        id,
        if name.is_empty() { format!("Parameter {id}") } else { name },
        Unit::Number { decimals: 2 },
        min,
        max,
        f64::from(info.defaultValue).clamp(min, max),
    );
    described.automatable = true;
    Some(described)
}

/// Its class info, as a binary property list.
fn save(unit: AudioUnit) -> Option<Vec<u8>> {
    let info = property::<*const CFPropertyList>(unit, kAudioUnitProperty_ClassInfo, std::ptr::null())?;
    // SAFETY: the unit gives its class info +1: ours to release.
    let info = unsafe { CFRetained::from_raw(NonNull::new(info.cast_mut())?) };
    // SAFETY: a live property list, written as binary.
    let data = unsafe { CFPropertyListCreateData(None, Some(&info), CFPropertyListFormat::BinaryFormat_v1_0, 0, std::ptr::null_mut()) }?;
    Some(data.to_vec())
}

fn load(unit: AudioUnit, bytes: &[u8]) -> Result<(), String> {
    let data = CFData::from_bytes(bytes);
    // SAFETY: our bytes read as an immutable property list.
    let info = unsafe { CFPropertyListCreateWithData(None, Some(&data), 0, std::ptr::null_mut(), std::ptr::null_mut()) }
        .ok_or("not a property list")?;
    let pointer: *const CFPropertyList = &*info;
    // SAFETY: a live unit reading a pointer to a live property list, which
    // it retains if it keeps it.
    let said = unsafe {
        AudioUnitSetProperty(
            unit,
            kAudioUnitProperty_ClassInfo,
            kAudioUnitScope_Global,
            0,
            &pointer as *const _ as *const c_void,
            std::mem::size_of::<*const CFPropertyList>() as u32,
        )
    };
    if said == 0 {
        Ok(())
    } else {
        Err(format!("it refused the state ({said})"))
    }
}

fn seconds_in_frames(seconds: Option<f64>, rate: u32) -> u32 {
    seconds.map_or(0, |seconds| (seconds * f64::from(rate)).round().max(0.0) as u32)
}

impl AuHost {
    pub fn new(setup: Setup) -> AuHost {
        AuHost(Arc::new(Inner {
            setup,
            known: Mutex::default(),
            next: AtomicU64::new(1),
        }))
    }

    fn scan_all(&self) -> ScanReport {
        let mut report = ScanReport::default();
        let mut guard = lock(&self.0.known);
        let known = &mut *guard;
        let health = &known.health;
        known.found.retain(|id, _| health.get(id).is_some_and(Health::is_blocked));
        for kind in [kAudioUnitType_Effect, kAudioUnitType_MusicDevice, kAudioUnitType_MusicEffect] {
            for (component, description) in components(kind) {
                let descriptor = describe(component, &description);
                if known.health.get(&descriptor.id).is_some_and(Health::is_blocked) {
                    report.blocked.push(descriptor.id);
                    continue;
                }
                known.found.insert(descriptor.id.clone(), (descriptor.clone(), description));
                report.found.push(descriptor);
            }
        }
        known.scanned = true;
        report
    }

    fn with_instance<R>(&self, instance: InstanceId, job: impl FnOnce(&mut Hosted) -> Result<R, PluginError>) -> Result<R, PluginError> {
        job(lock(&self.0.known)
            .instances
            .get_mut(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?)
    }

    /// The sound of `instance`, as its own type: refused unless it's active.
    pub fn processor(&self, instance: InstanceId, rate: f32) -> Result<AuProcessor, PluginError> {
        self.with_instance(instance, |hosted| {
            let (Lifecycle::Active { max_frames, .. } | Lifecycle::Processing { max_frames, .. }) = hosted.lifecycle else {
                return Err(PluginError::NotActive);
            };
            let (mut producer, consumer) = rtrb::RingBuffer::new(1024);
            for (id, _) in &hosted.parameters {
                let mut value = 0.0;
                // SAFETY: a live unit writing one of its values into ours.
                if unsafe { AudioUnitGetParameter(hosted.unit.0, *id, kAudioUnitScope_Global, 0, NonNull::from(&mut value)) } == 0 {
                    let _ = producer.push((*id, value));
                }
            }
            hosted.values = Some(producer);
            let latency = seconds_in_frames(property::<f64>(hosted.unit.0, kAudioUnitProperty_Latency, 0.0), rate as u32);
            audio::AuProcessor::new(audio::Making {
                unit: Arc::clone(&hosted.unit),
                instrument: hosted.instrument,
                parameters: hosted.parameters.clone(),
                values: consumer,
                max_frames,
                rate: f64::from(rate),
                latency,
            })
            .map_err(|why| PluginError::LoadFailed {
                id: hosted.plugin.to_string(),
                why,
            })
        })
    }
}

fn known_parameter<'a>(hosted: &'a Hosted, parameter: &ParameterId) -> Result<(u32, &'a Parameter), PluginError> {
    hosted
        .parameters
        .iter()
        .find(|(_, described)| described.id == *parameter)
        .map(|(id, described)| (*id, described))
        .ok_or_else(|| PluginError::NoSuchParameter { id: parameter.clone() })
}

impl PluginHost for AuHost {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        if formats.contains(&Format::Au) {
            self.scan_all()
        } else {
            ScanReport::default()
        }
    }

    /// Every Audio Unit of this Mac: the system's list, read when it's first
    /// asked for.
    fn plugins(&self) -> Vec<Descriptor> {
        if !lock(&self.0.known).scanned {
            self.scan_all();
        }
        lock(&self.0.known)
            .found
            .values()
            .map(|(descriptor, _)| descriptor.clone())
            .collect()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        if id.format != Format::Au || codes_of(&id.id).is_none() {
            return Err(PluginError::NoSuchPlugin { id: id.to_string() });
        }
        if !lock(&self.0.known).scanned {
            self.scan_all();
        }
        lock(&self.0.known)
            .found
            .get(&id)
            .map(|(descriptor, _)| descriptor.clone())
            .ok_or(PluginError::NoSuchPlugin { id: id.to_string() })
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        if let Health::Blocked { why } = self.health(id.clone()) {
            return Err(PluginError::Blocked { id: id.to_string(), why });
        }
        let descriptor = self.describe(id.clone())?;
        let mut description = lock(&self.0.known)
            .found
            .get(&id)
            .map(|(_, description)| *description)
            .ok_or(PluginError::NoSuchPlugin { id: id.to_string() })?;
        let failed = |why: String| PluginError::LoadFailed { id: id.to_string(), why };
        // SAFETY: our description, for the call.
        let component = unsafe { AudioComponentFindNext(std::ptr::null_mut(), NonNull::from(&mut description)) };
        if component.is_null() {
            return Err(failed("it's no longer installed".into()));
        }
        let mut unit: AudioUnit = std::ptr::null_mut();
        // SAFETY: a live component making an instance into ours.
        let said = unsafe { AudioComponentInstanceNew(component, NonNull::from(&mut unit)) };
        if said != 0 || unit.is_null() {
            return Err(failed(format!("it wouldn't open ({said})")));
        }
        let unit = Arc::new(OwnedUnit(unit));
        let instance = InstanceId(self.0.next.fetch_add(1, Ordering::Relaxed));
        let parameters = parameters_of(unit.0);
        let listening = crate::listener::Listening::to(unit.0, &parameters);
        lock(&self.0.known).instances.insert(
            instance,
            Hosted {
                plugin: id,
                listening,
                unit,
                lifecycle: Lifecycle::Inactive,
                parameters,
                instrument: descriptor.instrument,
                editor: None,
                values: None,
                set: BTreeMap::new(),
            },
        );
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        let hosted = lock(&self.0.known)
            .instances
            .remove(&instance)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        // Its view goes first (at the main loop's next step), before the unit it draws.
        drop(hosted.editor);
        if matches!(hosted.lifecycle, Lifecycle::Active { .. } | Lifecycle::Processing { .. }) {
            // SAFETY: an initialised unit, uninitialised before it's disposed of.
            unsafe { AudioUnitUninitialize(hosted.unit.0) };
        }
        Ok(())
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.with_instance(instance, |hosted| {
            let rate = match hosted.lifecycle {
                Lifecycle::Active { rate, .. } | Lifecycle::Processing { rate, .. } => rate,
                Lifecycle::Inactive | Lifecycle::Crashed { .. } => 48_000,
            };
            let tail = match property::<f64>(hosted.unit.0, kAudioUnitProperty_TailTime, 0.0) {
                Some(seconds) if seconds.is_infinite() => Tail::Infinite,
                seconds => match seconds_in_frames(seconds, rate) {
                    0 => Tail::None,
                    frames => Tail::Frames(frames),
                },
            };
            Ok(Instance {
                id: instance,
                plugin: hosted.plugin.clone(),
                lifecycle: hosted.lifecycle.clone(),
                latency: Latency(seconds_in_frames(
                    property::<f64>(hosted.unit.0, kAudioUnitProperty_Latency, 0.0),
                    rate,
                )),
                tail,
                editor: hosted.editor.as_ref().filter(|editor| editor.open()).map(|editor| editor.token),
            })
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.with_instance(action.instance(), |hosted| {
            let next = hosted.lifecycle.apply(&action)?;
            match action {
                InstanceAction::Activate { rate, max_frames, .. } => {
                    audio::prepare(hosted.unit.0, rate, max_frames, !hosted.instrument).map_err(|why| PluginError::LoadFailed {
                        id: hosted.plugin.to_string(),
                        why,
                    })?;
                    // SAFETY: a live unit, prepared above.
                    let said = unsafe { AudioUnitInitialize(hosted.unit.0) };
                    if said != 0 {
                        return Err(PluginError::LoadFailed {
                            id: hosted.plugin.to_string(),
                            why: format!("it wouldn't initialise ({said})"),
                        });
                    }
                }
                // SAFETY: an initialised unit.
                InstanceAction::Deactivate { .. } => unsafe {
                    AudioUnitUninitialize(hosted.unit.0);
                },
                InstanceAction::StartProcessing { .. } => {}
                // SAFETY: an initialised unit, its tails cleared.
                InstanceAction::StopProcessing { .. } => unsafe {
                    AudioUnitReset(hosted.unit.0, kAudioUnitScope_Global, 0);
                },
            }
            hosted.lifecycle = next;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.with_instance(instance, |hosted| {
            Ok(hosted.parameters.iter().map(|(_, parameter)| parameter.clone()).collect())
        })
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.with_instance(instance, |hosted| {
            let (id, described) = known_parameter(hosted, &parameter)?;
            let mut value = 0.0;
            // SAFETY: a live unit writing one of its values into ours.
            unsafe { AudioUnitGetParameter(hosted.unit.0, id, kAudioUnitScope_Global, 0, NonNull::from(&mut value)) };
            let given = hosted.set.get(&id).copied().filter(|given| described.plain(*given) as f32 == value);
            Ok(given.unwrap_or_else(|| described.normalize(f64::from(value))))
        })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.with_instance(instance, |hosted| {
            let (id, described) = known_parameter(hosted, &parameter)?;
            let plain = described.plain(value) as f32;
            hosted.set.insert(id, value);
            // Its sound's next block sets it, on the render thread; with no
            // sound (or a full queue), it's set here.
            let queued = hosted.values.as_mut().is_some_and(|values| values.push((id, plain)).is_ok());
            if !queued {
                // SAFETY: a live unit; a value in its parameter's range.
                unsafe { AudioUnitSetParameter(hosted.unit.0, id, kAudioUnitScope_Global, 0, plain, 0) };
            }
            Ok(())
        })
    }

    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        self.with_instance(instance, |hosted| {
            let (_, described) = known_parameter(hosted, &parameter)?;
            Ok(described.text(described.plain(value)))
        })
    }

    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        self.with_instance(instance, |hosted| {
            let (_, described) = known_parameter(hosted, &parameter)?;
            let plain = described
                .parse(&text)
                .map_err(|_| PluginError::UnreadableValue { text: text.clone() })?;
            Ok(described.normalize(plain))
        })
    }

    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.with_instance(instance, |hosted| {
            Ok(hosted.listening.as_ref().map(crate::listener::Listening::take).unwrap_or_default())
        })
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.with_instance(instance, |hosted| {
            save(hosted.unit.0).map(State).ok_or(PluginError::BadState {
                why: "it gave no state".into(),
            })
        })
    }

    /// No layouts of its own: it keeps its ports.
    fn set_main_channels(&self, instance: InstanceId, _channels: u16) -> Result<Ports, PluginError> {
        let plugin = self.instance(instance)?.plugin;
        Ok(self.describe(plugin)?.ports)
    }

    /// Not told yet: an Audio Unit has a property for it (`kAudioUnitProperty_OfflineRender`).
    fn set_offline(&self, instance: InstanceId, _offline: bool) -> Result<(), PluginError> {
        self.with_instance(instance, |hosted| match hosted.lifecycle {
            Lifecycle::Inactive => Ok(()),
            _ => Err(PluginError::AlreadyActive),
        })
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.with_instance(instance, |hosted| {
            load(hosted.unit.0, &state.0).map_err(|why| PluginError::BadState { why })
        })
    }

    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        let token = EditorToken(instance.0);
        let wanted = {
            let known = lock(&self.0.known);
            let hosted = known.instances.get(&instance).ok_or(PluginError::NoSuchInstance { id: instance })?;
            if hosted.editor.as_ref().is_some_and(Editor::open) {
                return Ok(token);
            }
            if !self.0.setup.editors {
                return Err(PluginError::NoEditor);
            }
            let title = known
                .found
                .get(&hosted.plugin)
                .map_or_else(|| hosted.plugin.to_string(), |(descriptor, _)| descriptor.name.clone());
            (Arc::clone(&hosted.unit), title)
        };
        // Its view, where it has one and there are windows; otherwise its
        // parameters are its editor (the host draws them).
        let showing = match &self.0.setup.shown {
            Some(shown) if editor::has_view(wanted.0.0) => Some(editor::show(wanted.0, wanted.1, shown)?),
            _ => None,
        };
        self.with_instance(instance, |hosted| {
            hosted.editor = Some(Editor { token, showing });
            Ok(token)
        })
    }

    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.with_instance(instance, |hosted| {
            hosted.editor.take().filter(Editor::open).map(drop).ok_or(PluginError::EditorClosed)
        })
    }

    fn health(&self, id: PluginId) -> Health {
        lock(&self.0.known).health.get(&id).cloned().unwrap_or_default()
    }

    fn set_blocked(&self, id: PluginId, blocked: bool) {
        let health = if blocked {
            Health::Blocked {
                why: "blocked by hand".into(),
            }
        } else {
            Health::Fine
        };
        let mut known = lock(&self.0.known);
        known.health.insert(id, health);
        if !blocked {
            known.scanned = false;
        }
    }
}

/// An Audio Unit is installed by the system, not loaded from a path the
/// host knows: there's no bundle to reload.
impl Reloading for AuHost {
    fn reload(&self, path: String) -> Result<ReloadReport, ReloadError> {
        Err(ReloadError::NotABundle { path })
    }
}

/// Its sound, as every format's host gives it.
impl plugin_audio::PluginSound for AuHost {
    fn sound(&self, instance: InstanceId, rate: f32) -> Result<Box<dyn processor::Processor>, PluginError> {
        Ok(Box::new(self.processor(instance, rate)?))
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Apple's delay, which every Mac has.
    fn delay() -> PluginId {
        PluginId::new(Format::Au, "aufx.dely.appl")
    }

    #[test]
    fn its_list_is_there_before_one_is_asked_for_by_name() {
        let listed = AuHost::new(Setup::default()).plugins();
        assert!(listed.iter().any(|plugin| plugin.id == delay()), "{} listed", listed.len());
    }

    #[test]
    fn what_its_own_ui_does_reaches_the_host_as_its_changes() {
        let host = AuHost::new(Setup::default());
        let instance = host.instantiate(delay()).unwrap();
        let (unit, (id, described)) = host
            .with_instance(instance, |hosted| Ok((hosted.unit.0 as usize, hosted.parameters[0].clone())))
            .unwrap();
        let value = described.min + (described.max - described.min) / 4.0;
        crate::listener::as_its_ui(unit as AudioUnit, id, value as f32);
        // Heard on the listener's own run loop: until all three came.
        let mut heard = Vec::new();
        let until = Instant::now() + Duration::from_secs(5);
        while heard.len() < 3 && Instant::now() < until {
            heard.extend(host.changes(instance).unwrap());
            std::thread::yield_now();
        }
        let parameter = described.id.clone();
        assert_eq!(
            heard,
            [
                ParameterChange::Begin {
                    parameter: parameter.clone()
                },
                ParameterChange::Value {
                    parameter: parameter.clone(),
                    value: described.normalize(f64::from(value as f32)),
                },
                ParameterChange::End { parameter },
            ]
        );
        host.release(instance).unwrap();
    }
}
