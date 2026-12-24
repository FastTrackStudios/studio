//! What an Audio Unit's own UI does to its parameters, heard by the host:
//! an event listener (AudioToolbox's `AUEventListener`) on a run loop of a
//! thread of its own, telling each instance's changes (a gesture's begin
//! and end, and each value) as `ParameterChange`s, kept until the host asks.
//!
//! The host's own values (`AudioUnitSetParameter`) send no event, so what's
//! heard is what the plug-in did. AudioToolbox's bindings leave the event
//! listener out; its few calls are declared here as `AudioUnitUtilities.h`
//! has them.

use std::{
    ffi::c_void,
    sync::{Arc, Mutex, OnceLock, PoisonError, mpsc},
    time::Duration,
};

use objc2_audio_toolbox::{AudioUnit, AudioUnitParameter, AudioUnitParameterValue, kAudioUnitScope_Global};
use objc2_core_foundation::{CFRunLoop, CFRunLoopRunResult, CFString, kCFRunLoopDefaultMode};
use parameters::{Parameter, ParameterId};
use plugin_host::ParameterChange;

/// `AudioUnitEvent`: its type, then a parameter (an `AudioUnitProperty`
/// in the union has the same size and layout).
#[repr(C)]
struct AudioUnitEvent {
    kind: u32,
    parameter: AudioUnitParameter,
}

const VALUE_CHANGE: u32 = 0;
const BEGIN_GESTURE: u32 = 1;
const END_GESTURE: u32 = 2;

type Listener = *mut c_void;
type Proc = unsafe extern "C-unwind" fn(
    user: *mut c_void,
    object: *mut c_void,
    event: *const AudioUnitEvent,
    host_time: u64,
    value: AudioUnitParameterValue,
);

#[link(name = "AudioToolbox", kind = "framework")]
unsafe extern "C-unwind" {
    fn AUEventListenerCreate(
        proc: Proc,
        user: *mut c_void,
        run_loop: *const CFRunLoop,
        mode: *const CFString,
        interval: f32,
        granularity: f32,
        listener: *mut Listener,
    ) -> i32;
    fn AUEventListenerAddEventType(listener: Listener, object: *mut c_void, event: *const AudioUnitEvent) -> i32;
    fn AUListenerDispose(listener: Listener) -> i32;
    #[cfg(test)]
    fn AUEventListenerNotify(listener: Listener, object: *mut c_void, event: *const AudioUnitEvent) -> i32;
    #[cfg(test)]
    fn AUParameterSet(
        listener: Listener,
        object: *mut c_void,
        parameter: *const AudioUnitParameter,
        value: AudioUnitParameterValue,
        offset: u32,
    ) -> i32;
}

/// The run loop the listeners are called on: a thread's own, started the
/// first time an instance is listened to.
fn run_loop() -> Option<&'static Looping> {
    static LOOP: OnceLock<Option<Looping>> = OnceLock::new();
    LOOP.get_or_init(|| {
        let (said, told) = mpsc::channel();
        std::thread::Builder::new()
            .name("au parameter listener".into())
            .spawn(move || {
                let Some(current) = CFRunLoop::current() else { return };
                let _ = said.send(Looping(current));
                loop {
                    // SAFETY: this thread's own run loop, run here.
                    let ran = unsafe { CFRunLoop::run_in_mode(kCFRunLoopDefaultMode, 1.0, false) };
                    if ran == CFRunLoopRunResult::Finished {
                        // Nothing on it yet: look again in a while.
                        std::thread::sleep(Duration::from_millis(20));
                    }
                }
            })
            .ok()?;
        told.recv().ok()
    })
    .as_ref()
}

/// The listener thread's run loop.
struct Looping(objc2_core_foundation::CFRetained<CFRunLoop>);

// SAFETY: a run loop is only named from other threads (a listener made on
// it); it runs on its own.
unsafe impl Send for Looping {}
// SAFETY: as above.
unsafe impl Sync for Looping {}

/// What one instance's listener keeps: its parameters, to read the values
/// heard, and the changes heard since the host last asked.
struct Heard {
    parameters: Vec<(u32, Parameter)>,
    changes: Mutex<Vec<ParameterChange>>,
}

/// One instance listened to. Dropping it stops listening.
pub struct Listening {
    listener: Listener,
    heard: Arc<Heard>,
}

// SAFETY: the listener is AudioToolbox's, disposed of once; it may be
// disposed of from any thread.
unsafe impl Send for Listening {}

impl Listening {
    /// Listen to `unit`'s `parameters`: each one's value and its gestures.
    /// `None` where AudioToolbox won't make a listener.
    pub fn to(unit: AudioUnit, parameters: &[(u32, Parameter)]) -> Option<Listening> {
        let looping = run_loop()?;
        let heard = Arc::new(Heard {
            parameters: parameters.to_vec(),
            changes: Mutex::default(),
        });
        let mut listener: Listener = std::ptr::null_mut();
        // SAFETY: our callback and the `Heard` it reads, kept alive by
        // `Listening` until the listener is disposed of; the listener
        // thread's run loop and its default mode.
        let said = unsafe {
            AUEventListenerCreate(
                heard_one,
                Arc::as_ptr(&heard).cast_mut().cast(),
                &*looping.0,
                kCFRunLoopDefaultMode.map_or(std::ptr::null(), |mode| mode as *const CFString),
                0.0,
                0.0,
                &mut listener,
            )
        };
        if said != 0 || listener.is_null() {
            return None;
        }
        for (id, _) in parameters {
            for kind in [VALUE_CHANGE, BEGIN_GESTURE, END_GESTURE] {
                let event = AudioUnitEvent {
                    kind,
                    parameter: AudioUnitParameter {
                        mAudioUnit: unit,
                        mParameterID: *id,
                        mScope: kAudioUnitScope_Global,
                        mElement: 0,
                    },
                };
                // SAFETY: a live listener and unit; our event, read for the call.
                unsafe { AUEventListenerAddEventType(listener, std::ptr::null_mut(), &event) };
            }
        }
        Some(Listening { listener, heard })
    }

    /// The changes heard since this was last asked.
    pub fn take(&self) -> Vec<ParameterChange> {
        std::mem::take(&mut *self.heard.changes.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl Drop for Listening {
    fn drop(&mut self) {
        // SAFETY: our listener, disposed of once; no call comes after (the
        // `Heard` it reads is dropped only after this).
        unsafe { AUListenerDispose(self.listener) };
    }
}

/// The listener's callback: one event heard.
unsafe extern "C-unwind" fn heard_one(
    user: *mut c_void,
    _: *mut c_void,
    event: *const AudioUnitEvent,
    _: u64,
    value: AudioUnitParameterValue,
) {
    // SAFETY: the `Heard` given when the listener was made, alive until
    // it's disposed of; AudioToolbox's event for the call.
    let (Some(heard), Some(event)) = (unsafe { user.cast::<Heard>().as_ref() }, unsafe { event.as_ref() }) else {
        return;
    };
    let Some((_, described)) = heard.parameters.iter().find(|(id, _)| *id == event.parameter.mParameterID) else {
        return;
    };
    let parameter: ParameterId = described.id.clone();
    let change = match event.kind {
        VALUE_CHANGE => ParameterChange::Value {
            parameter,
            value: described.normalize(f64::from(value)),
        },
        BEGIN_GESTURE => ParameterChange::Begin { parameter },
        END_GESTURE => ParameterChange::End { parameter },
        _ => return,
    };
    heard.changes.lock().unwrap_or_else(PoisonError::into_inner).push(change);
}

/// As the AU's own UI would: a gesture on parameter `id` of `unit`,
/// through to `value`. For tests.
#[cfg(test)]
pub fn as_its_ui(unit: AudioUnit, id: u32, value: f32) {
    let parameter = AudioUnitParameter {
        mAudioUnit: unit,
        mParameterID: id,
        mScope: kAudioUnitScope_Global,
        mElement: 0,
    };
    let event = |kind| AudioUnitEvent { kind, parameter };
    // SAFETY: a live unit; our events and parameter, read for each call.
    unsafe {
        AUEventListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &event(BEGIN_GESTURE));
        AUParameterSet(std::ptr::null_mut(), std::ptr::null_mut(), &parameter, value, 0);
        AUEventListenerNotify(std::ptr::null_mut(), std::ptr::null_mut(), &event(END_GESTURE));
    }
}
