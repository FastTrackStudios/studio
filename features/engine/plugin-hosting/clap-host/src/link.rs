//! What the control side, the host's main thread and an instance's
//! processor share about one instance. The processor touches only atomics
//! and the two queues' real-time ends; the mutexes here are the control
//! side's alone.

use std::{
    collections::BTreeMap,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering},
    },
};

use architect::rt::CommandSender;
use clack_extensions::params::{ParamInfo, ParamInfoFlags};
use parameters::{Parameter, ParameterId, Unit};
use plugin_host::{ParameterChange, Tail};

/// A value for the plug-in: CLAP's parameter id, its plain value, the
/// clock position it lands on (0: the next block's first frame), and
/// whether an envelope is playing it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ParameterIn {
    pub id: u32,
    pub value: f64,
    pub at: u64,
    /// From an envelope ([`Processor::automate`](processor::Processor::automate)),
    /// not set (a control, the slot's own value): on a frame both land on,
    /// the envelope's is sent last, so it's what the plug-in plays, as
    /// REAPER's read automation overrides a set value.
    pub automated: bool,
}

impl ParameterIn {
    /// Where `self` goes among `waiting` (in time order): after everything
    /// earlier; on its own frame, a set value after the set values there
    /// and before the automation, automation after both.
    pub(crate) fn place(&self, waiting: &[ParameterIn]) -> usize {
        waiting.partition_point(|already| already.at < self.at || (already.at == self.at && (self.automated || !already.automated)))
    }
}

/// What the plug-in sent out about its own parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum ParameterOut {
    Begin(u32),
    Value(u32, f64),
    End(u32),
}

impl ParameterOut {
    /// What `event`, from the plug-in, says of its own parameters. (This
    /// clack revision's `as_core_event` doesn't map the gesture events, so
    /// each is asked for by its type.)
    pub fn of(event: &clack_host::events::UnknownEvent) -> Option<ParameterOut> {
        use clack_host::events::event_types::{ParamGestureBeginEvent, ParamGestureEndEvent, ParamValueEvent};
        if let Some(value) = event.as_event::<ParamValueEvent>() {
            return value.param_id().map(|id| ParameterOut::Value(id.get(), value.value()));
        }
        if let Some(begin) = event.as_event::<ParamGestureBeginEvent>() {
            return begin.param_id().map(|id| ParameterOut::Begin(id.get()));
        }
        let end = event.as_event::<ParamGestureEndEvent>()?;
        end.param_id().map(|id| ParameterOut::End(id.get()))
    }
}

/// How many values may wait for the audio thread, and how many of the
/// plug-in's own changes may wait for the control side. More are dropped
/// and counted ([`Link::dropped`]).
pub(crate) const QUEUE: usize = 4096;

/// A tail of this many frames is "infinite".
const INFINITE: u32 = u32::MAX;

/// One instance, as every thread sees it.
pub(crate) struct Link {
    /// The processor leaves its CLAP half here between calls. Only one
    /// caller (a block or a stopped flush) can own it at a time.
    pub parked: crossbeam_utils::atomic::AtomicCell<Option<Box<crate::audio::Active>>>,
    pub immediate: AtomicBool,
    /// Activated (CLAP `activate` returned true) and not deactivated.
    pub active: AtomicBool,
    /// Asked to process (`StartProcessing`): the audio thread starts and
    /// stops the plug-in to match, in its next block.
    pub run: AtomicBool,
    /// Its latency, asked on the main thread at activation and whenever
    /// it says it changed.
    pub latency: AtomicU32,
    /// Its tail, asked on the audio thread after each block.
    pub tail: AtomicU32,
    /// A block it said failed (`CLAP_PROCESS_ERROR`): it runs no more.
    pub failed: AtomicBool,
    /// Values and changes dropped because a queue was full.
    pub dropped: AtomicU64,
    /// Control side only: its parameters, in its own order.
    parameters: Mutex<Vec<(u32, Parameter)>>,
    /// Control side only: the values last sent while it's active, which
    /// CLAP's `get_value` may not show until the audio thread has run.
    sent: Mutex<BTreeMap<u32, f64>>,
    /// Control side only: the running processor's queue, while it has one.
    pub queue: Mutex<Option<CommandSender<ParameterIn>>>,
    /// Control side only: the real-time end of the plug-in's changes going
    /// out, while it has a processor, and what was read from it.
    pub changes: Mutex<Changes>,
    /// Main thread only: where a rebuilt instance's audio half goes to the
    /// running processor (a reload while it plays).
    pub swap: Mutex<Option<rtrb::Producer<Swap>>>,
}

/// A rebuilt instance's audio half on its way to the running processor,
/// with its own `tail` extension (an extension belongs to one instance)
/// and the latency it was activated with: one that differs from what the
/// processor plays waits for the graph to compensate it.
pub(crate) struct Swap {
    pub audio: clack_host::prelude::PluginAudioProcessor<crate::handlers::Host>,
    pub tail: Option<clack_extensions::tail::PluginTail>,
    pub latency: u32,
}

#[derive(Default)]
pub(crate) struct Changes {
    pub from_audio: Option<rtrb::Consumer<ParameterOut>>,
    pub read: Vec<ParameterOut>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing holding these panics halfway through a change.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Link {
    pub fn new(parameters: Vec<(u32, Parameter)>) -> Link {
        Link {
            parked: crossbeam_utils::atomic::AtomicCell::new(None),
            immediate: AtomicBool::new(false),
            active: AtomicBool::new(false),
            run: AtomicBool::new(false),
            latency: AtomicU32::new(0),
            tail: AtomicU32::new(0),
            failed: AtomicBool::new(false),
            dropped: AtomicU64::new(0),
            parameters: Mutex::new(parameters),
            sent: Mutex::default(),
            queue: Mutex::default(),
            changes: Mutex::default(),
            swap: Mutex::default(),
        }
    }

    /// Each parameter with CLAP's id for it, in the plug-in's order (an
    /// effect slot's numbering). Control side.
    pub(crate) fn numbered(&self) -> Vec<(u32, Parameter)> {
        lock(&self.parameters).clone()
    }

    pub fn parameters(&self) -> Vec<Parameter> {
        lock(&self.parameters).iter().map(|(_, parameter)| parameter.clone()).collect()
    }

    pub fn set_parameters(&self, parameters: Vec<(u32, Parameter)>) {
        *lock(&self.parameters) = parameters;
    }

    /// CLAP's id for `parameter`, and its description.
    pub fn find(&self, parameter: &ParameterId) -> Option<(u32, Parameter)> {
        lock(&self.parameters)
            .iter()
            .find(|(_, described)| described.id == *parameter)
            .cloned()
    }

    /// The description of CLAP's parameter `id`.
    pub fn by_clap(&self, id: u32) -> Option<Parameter> {
        lock(&self.parameters)
            .iter()
            .find(|(clap, _)| *clap == id)
            .map(|(_, parameter)| parameter.clone())
    }

    pub fn sent(&self, id: u32) -> Option<f64> {
        lock(&self.sent).get(&id).copied()
    }

    pub fn remember(&self, id: u32, value: f64) {
        lock(&self.sent).insert(id, value);
    }

    pub fn forget_sent(&self) {
        lock(&self.sent).clear();
    }

    /// Send `value` to the running processor. False if there is none.
    pub fn send(&self, value: ParameterIn) -> bool {
        let queue = lock(&self.queue);
        let Some(queue) = queue.as_ref() else { return false };
        if queue.send(value).is_err() {
            self.dropped.fetch_add(1, Ordering::Relaxed);
        } else if value.at == 0 {
            self.immediate.store(true, Ordering::Release);
        }
        true
    }

    /// Everything the plug-in changed itself since last asked, as the
    /// contract says it.
    pub fn take_changes(&self) -> Vec<ParameterChange> {
        let read = {
            let mut changes = lock(&self.changes);
            let Changes { from_audio, read } = &mut *changes;
            if let Some(from_audio) = from_audio {
                while let Ok(change) = from_audio.pop() {
                    read.push(change);
                }
            }
            std::mem::take(read)
        };
        read.into_iter()
            .filter_map(|change| {
                let id = match change {
                    ParameterOut::Begin(id) | ParameterOut::Value(id, _) | ParameterOut::End(id) => id,
                };
                let described = self.by_clap(id)?;
                let parameter = described.id.clone();
                Some(match change {
                    ParameterOut::Begin(_) => ParameterChange::Begin { parameter },
                    ParameterOut::Value(_, value) => {
                        self.remember(id, value);
                        ParameterChange::Value {
                            parameter,
                            value: described.normalize(value),
                        }
                    }
                    ParameterOut::End(_) => ParameterChange::End { parameter },
                })
            })
            .collect()
    }

    pub fn note(&self, change: ParameterOut) {
        lock(&self.changes).read.push(change);
    }

    pub fn tail(&self) -> Tail {
        match self.tail.load(Ordering::Acquire) {
            0 => Tail::None,
            INFINITE => Tail::Infinite,
            frames => Tail::Frames(frames),
        }
    }

    pub fn store_tail(&self, frames: Option<u32>) {
        self.tail.store(frames.unwrap_or(INFINITE), Ordering::Release);
    }
}

/// A CLAP parameter as the contract describes one: its id as a number, its
/// range and default as plain values (CLAP's values are plain), in steps
/// when it says it's stepped. Its text is the plug-in's own.
pub(crate) fn describe(info: &ParamInfo) -> Parameter {
    let (min, max) = (info.min_value.min(info.max_value), info.min_value.max(info.max_value));
    let name = String::from_utf8_lossy(info.name).trim().to_string();
    let mut parameter = Parameter::new(
        info.id.get(),
        if name.is_empty() {
            format!("Parameter {}", info.id.get())
        } else {
            name
        },
        Unit::Number { decimals: 2 },
        min,
        max,
        info.default_value.clamp(min, max),
    );
    if info.flags.intersects(ParamInfoFlags::IS_STEPPED | ParamInfoFlags::IS_ENUM) {
        let steps = (max - min).round() as u32 + 1;
        if steps >= 2 {
            parameter = parameter.with_steps(steps);
        }
    }
    parameter.automatable = info.flags.contains(ParamInfoFlags::IS_AUTOMATABLE);
    parameter.own_text = true;
    parameter
}

#[cfg(test)]
mod place_tests {
    use super::ParameterIn;

    fn value(at: u64, value: f64, automated: bool) -> ParameterIn {
        ParameterIn {
            id: 0,
            value,
            at,
            automated,
        }
    }

    /// Queued in the order they arrive, each placed as `place` says.
    fn queue(arriving: &[ParameterIn]) -> Vec<f64> {
        let mut waiting: Vec<ParameterIn> = Vec::new();
        for v in arriving {
            let at = v.place(&waiting);
            waiting.insert(at, *v);
        }
        waiting.iter().map(|v| v.value).collect()
    }

    /// On a frame both land on, the envelope's value is sent last (the
    /// plug-in plays it), however they arrived; set values keep their order;
    /// time order comes first.
    #[test]
    fn on_a_shared_frame_automation_goes_last_and_set_values_keep_their_order() {
        // The envelope's -12 dB queued, then the slot's own 0 dB set for the same frame.
        assert_eq!(queue(&[value(0, -12.0, true), value(0, 0.0, false)]), [0.0, -12.0]);
        assert_eq!(queue(&[value(0, 0.0, false), value(0, -12.0, true)]), [0.0, -12.0]);
        assert_eq!(
            queue(&[
                value(5, 1.0, false),
                value(5, 2.0, false),
                value(5, 9.0, true),
                value(5, 3.0, false)
            ]),
            [1.0, 2.0, 3.0, 9.0]
        );
        assert_eq!(
            queue(&[value(9, 9.0, true), value(4, 4.0, false), value(4, 5.0, true), value(1, 1.0, true)]),
            [1.0, 4.0, 5.0, 9.0]
        );
    }
}
