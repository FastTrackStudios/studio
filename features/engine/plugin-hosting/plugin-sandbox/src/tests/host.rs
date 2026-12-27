//! The sandbox host with each child on a thread of this process (the real
//! program is tested from its assembly): the host's promises, the child's
//! sound heard through the graph's processor, a child that ends unasked
//! reported crashed with its slot passing dry, and one that hangs killed.

use std::{
    io::{BufRead, BufReader, PipeWriter, Write},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use crate::{
    SandboxHost, Setup,
    child::{self, Opened},
    launch::{Launch, Launched, Process},
};
use audio::Audio;
use parameters::Normalized;
use plugin_audio::PluginSound;
use plugin_host::{Descriptor, Health, InstanceAction, InstanceId, Lifecycle, PluginError, PluginHost};
use plugin_host_fake::FakeHost;
use processor::{Format, Rig};
use time::{Block, SampleRate};

const FRAMES: u32 = 128;
const RATE: u32 = 48_000;

/// A child on a thread, its input relayed so the test can cut it (the
/// child then ends unasked, as a crash would end a process).
struct Threaded {
    input: Arc<Mutex<Option<PipeWriter>>>,
    thread: Option<JoinHandle<()>>,
    /// Hangs every answer while set: a plug-in stuck in a call.
    hang: Arc<AtomicBool>,
    /// Killed: it reads as ended from then on, as a killed process can be
    /// at once (the race a loaded machine shows).
    killed: bool,
}

impl Process for Threaded {
    fn ended(&mut self) -> Option<String> {
        if self.killed {
            return Some("it was killed".into());
        }
        self.thread
            .as_ref()
            .is_some_and(JoinHandle::is_finished)
            .then(|| "its thread ended".into())
    }

    fn kill(&mut self) {
        self.killed = true;
        self.hang.store(false, Ordering::Release);
        self.input.lock().unwrap_or_else(PoisonError::into_inner).take();
    }
}

/// What a test can do to the children it launched.
#[derive(Default)]
struct Children {
    inputs: Mutex<Vec<Arc<Mutex<Option<PipeWriter>>>>>,
    hang: Arc<AtomicBool>,
}

impl Children {
    /// How many children were launched.
    fn launched(&self) -> usize {
        self.inputs.lock().unwrap().len()
    }

    /// End the last child as a crash would.
    fn crash_last(&self) {
        let inputs = self.inputs.lock().unwrap();
        inputs.last().unwrap().lock().unwrap().take();
    }
}

struct ThreadLaunch(Arc<Children>);

/// The child's output, held while the test says it hangs.
struct Hanging<W> {
    to: W,
    hang: Arc<AtomicBool>,
}

impl<W: Write> Write for Hanging<W> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        while self.hang.load(Ordering::Acquire) {
            std::thread::yield_now();
        }
        self.to.write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.to.flush()
    }
}

impl Launch for ThreadLaunch {
    fn launch(&self, _: &Descriptor) -> std::io::Result<Launched> {
        let (relay_reads, host_writes) = std::io::pipe()?;
        let (child_reads, child_input) = std::io::pipe()?;
        let (from, child_writes) = std::io::pipe()?;
        let input = Arc::new(Mutex::new(Some(child_input)));
        let relayed = Arc::clone(&input);
        std::thread::spawn(move || {
            let mut lines = BufReader::new(relay_reads);
            let mut line = String::new();
            while lines.read_line(&mut line).is_ok_and(|read| read > 0) {
                let mut input = relayed.lock().unwrap_or_else(PoisonError::into_inner);
                let Some(to) = input.as_mut() else { return };
                if to.write_all(line.as_bytes()).is_err() {
                    return;
                }
                line.clear();
            }
            input_closed(&relayed);
        });
        let hang = Arc::clone(&self.0.hang);
        let hanging = Arc::clone(&hang);
        let thread = std::thread::spawn(move || {
            let host = Arc::new(FakeHost::new());
            let open = move |_: &Descriptor, _: Arc<dyn clap_extensions::host::HostActions>| {
                Ok::<_, PluginError>(Opened {
                    host: host.clone(),
                    sound: host.clone(),
                    feed: None,
                })
            };
            let to = Hanging {
                to: child_writes,
                hang: hanging,
            };
            // A broken pipe ends the child, as it would end a process.
            let _ = child::run(&open, Box::new(BufReader::new(child_reads)), Box::new(to));
        });
        self.0.inputs.lock().unwrap().push(Arc::clone(&input));
        Ok(Launched {
            to: Box::new(host_writes),
            from: Box::new(BufReader::new(from)),
            process: Box::new(Threaded {
                input,
                thread: Some(thread),
                hang,
                killed: false,
            }),
        })
    }
}

/// The engine closed the child's pipe: the child's input closes too.
fn input_closed(input: &Mutex<Option<PipeWriter>>) {
    input.lock().unwrap_or_else(PoisonError::into_inner).take();
}

fn sandbox() -> (SandboxHost, Arc<Children>) {
    sandbox_of_at_most(4)
}

/// A sandbox running at most `most` children.
fn sandbox_of_at_most(most: usize) -> (SandboxHost, Arc<Children>) {
    let wait = crate::Wait::Live {
        deadline: Duration::from_millis(500),
    };
    sandbox_waiting(most, wait)
}

/// A sandbox running at most `most` children, its live blocks waited for
/// as `wait` says.
fn sandbox_waiting(most: usize, wait: crate::Wait) -> (SandboxHost, Arc<Children>) {
    // Long: a child that only waits for a busy computer hasn't hung.
    sandbox_answering(most, wait, Duration::from_secs(30))
}

/// [`sandbox_waiting`], a child that doesn't answer `within` taken as hung.
fn sandbox_answering(most: usize, wait: crate::Wait, within: Duration) -> (SandboxHost, Arc<Children>) {
    let children = Arc::new(Children::default());
    let host = SandboxHost::new(Setup {
        launch: Arc::new(ThreadLaunch(Arc::clone(&children))),
        catalog: Arc::new(FakeHost::new()),
        wait,
        answer_within: within,
        regions: std::env::temp_dir(),
        actions: None,
        most_processes: most,
    });
    (host, children)
}

/// Its promises, as every host's.
mod promises {
    use super::*;

    fn host() -> SandboxHost {
        sandbox().0
    }

    plugin_host_conformance::suite!(host, plugin_host_fake::gain());
}

fn active(host: &SandboxHost) -> InstanceId {
    let instance = host.instantiate(plugin_host_fake::gain()).unwrap();
    host.execute(InstanceAction::Activate {
        instance,
        rate: RATE,
        max_frames: FRAMES,
    })
    .unwrap();
    host.execute(InstanceAction::StartProcessing { instance }).unwrap();
    instance
}

/// One block of `level`; the left channel's first sample out.
fn block(rig: &mut Rig, sound: &mut dyn processor::Processor, n: u64, level: f32) -> f32 {
    rig.clear_inputs(FRAMES);
    rig.input::<Audio>(0).unwrap().channel_mut(0).fill(level);
    rig.run(sound, &Block::new(n * u64::from(FRAMES), FRAMES, SampleRate::constant(RATE)));
    rig.output::<Audio>(0).unwrap().channel(0)[0]
}

fn rig(sound: &dyn processor::Processor) -> Rig {
    Rig::new(
        sound,
        &Format {
            max_frames: FRAMES,
            channels: 2,
            events: 16,
        },
    )
}

/// Until `done`, or panic after five seconds.
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < Duration::from_secs(5), "{what} never happened");
        std::thread::yield_now();
    }
}

#[test]
fn a_sandboxed_instance_s_sound_follows_its_values() {
    let (host, _) = sandbox();
    let instance = active(&host);
    let gain = host.parameters(instance).unwrap()[0].clone();
    host.set_value(instance, gain.id.clone(), gain.normalize(-6.0)).unwrap();
    let mut sound = host.sound(instance, RATE as f32).unwrap();
    let mut rig = rig(&*sound);
    // A child's thread can take longer than the deadline to start serving
    // (its first blocks pass dry): given time, not one try.
    let mut n = 0;
    let mut heard = 1.0;
    let started = Instant::now();
    while heard == 1.0 && started.elapsed() < Duration::from_secs(5) {
        heard = block(&mut rig, &mut *sound, n, 1.0);
        n += 1;
        std::thread::yield_now();
    }
    assert!((heard - 0.501).abs() < 0.01, "-6 dB: {heard}");
    host.release(instance).unwrap();
}

/// A render's copy of the song shares the live engine's host (#1612): its
/// sound waits for every block, from the first, where a live one gives up.
#[test]
fn an_offline_sound_waits_for_every_block_on_a_host_that_plays_live() {
    let (host, _) = sandbox_waiting(4, crate::Wait::Live { deadline: Duration::ZERO });
    let instance = active(&host);
    let gain = host.parameters(instance).unwrap()[0].clone();
    host.set_value(instance, gain.id.clone(), gain.normalize(-6.0)).unwrap();
    let mut sound = host.offline_sound(instance, RATE as f32).unwrap();
    let mut rig = rig(&*sound);
    for n in 0..500 {
        let heard = block(&mut rig, &mut *sound, n, 1.0);
        assert!((heard - 0.501).abs() < 0.01, "block {n} passed dry: {heard}");
    }
    assert_eq!(host.late(instance), Ok(0));
    host.release(instance).unwrap();
}

#[test]
fn a_child_that_ends_unasked_crashed_and_its_slot_passes_dry() {
    let (host, children) = sandbox();
    let instance = active(&host);
    let mut sound = host.sound(instance, RATE as f32).unwrap();
    let mut rig = rig(&*sound);
    block(&mut rig, &mut *sound, 0, 0.5);
    children.crash_last();
    until("the crash being seen", || {
        matches!(host.instance(instance).map(|it| it.lifecycle), Ok(Lifecycle::Crashed { .. }))
    });
    let started = Instant::now();
    for n in 1..50 {
        assert_eq!(block(&mut rig, &mut *sound, n, 0.5), 0.5, "dry");
    }
    assert!(started.elapsed() < Duration::from_millis(400), "no block waited for the dead child");
    // The watcher records the crash once, as it sees the child end.
    until("the crash in its health", || {
        matches!(host.health(plugin_host_fake::gain()), Health::Crashing { crashes: 1, .. })
    });
    assert!(matches!(host.parameters(instance), Err(PluginError::Crashed { .. })));
}

#[test]
fn a_child_that_hangs_is_killed_and_reported() {
    let wait = crate::Wait::Live {
        deadline: Duration::from_millis(500),
    };
    let (host, children) = sandbox_answering(4, wait, Duration::from_secs(1));
    let instance = active(&host);
    children.hang.store(true, Ordering::Release);
    let refused = host.parameters(instance).unwrap_err();
    assert!(
        matches!(refused, PluginError::Crashed { ref why } if why.contains("didn't answer")),
        "{refused:?}"
    );
    until("the hung child ending", || {
        matches!(host.instance(instance).map(|it| it.lifecycle), Ok(Lifecycle::Crashed { .. }))
    });
}

#[test]
fn a_released_child_ends_without_a_crash() {
    let (host, _) = sandbox();
    let instance = active(&host);
    host.release(instance).unwrap();
    assert_eq!(host.instance(instance), Err(PluginError::NoSuchInstance { id: instance }));
    assert_eq!(host.health(plugin_host_fake::gain()), Health::Fine);
}

#[test]
fn a_reloaded_instance_keeps_its_values_and_its_sound_keeps_playing() {
    use plugin_host::Reloading;
    let (host, _) = sandbox();
    let instance = active(&host);
    let gain = host.parameters(instance).unwrap()[0].clone();
    host.set_value(instance, gain.id.clone(), gain.normalize(-6.0)).unwrap();
    let mut sound = host.sound(instance, RATE as f32).unwrap();
    let mut rig = rig(&*sound);
    let mut before = 1.0;
    let mut n = 0;
    let started = Instant::now();
    while before == 1.0 && started.elapsed() < Duration::from_secs(5) {
        before = block(&mut rig, &mut *sound, n, 1.0);
        n += 1;
        std::thread::yield_now();
    }
    assert!((before - 0.501).abs() < 0.01, "-6 dB before the reload: {before}");
    let path = host.describe(plugin_host_fake::gain()).unwrap().path.unwrap();
    let report = host.reload(path).unwrap();
    assert_eq!((report.instances, report.reloaded), (1, 1), "{:?}", report.failed);
    assert!(matches!(host.instance(instance).unwrap().lifecycle, Lifecycle::Processing { .. }));
    // The new child's first blocks pass dry until it serves, and a dry
    // block doesn't wait: given time, not a number of tries.
    let mut after = 0.0;
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        after = block(&mut rig, &mut *sound, n, 1.0);
        n += 1;
        if after == before {
            break;
        }
        std::thread::yield_now();
    }
    assert_eq!(after, before, "the same sound, from the new child, through the same processor");
}

/// Twenty instances of one plug-in: a mix's ten and a render's copy of
/// them, each with a value of its own (in 32nds, exact in binary).
fn twenty_gains(host: &SandboxHost) -> Vec<InstanceId> {
    let instances: Vec<InstanceId> = (0..20).map(|_| host.instantiate(plugin_host_fake::gain()).unwrap()).collect();
    let gain = host.parameters(instances[0]).unwrap()[0].id.clone();
    for (n, instance) in instances.iter().enumerate() {
        host.set_value(*instance, gain.clone(), Normalized::new(n as f64 / 32.0)).unwrap();
    }
    instances
}

#[test]
fn every_instance_of_a_plug_in_shares_one_process() {
    let (host, children) = sandbox();
    let instances = twenty_gains(&host);
    assert_eq!((children.launched(), host.processes()), (1, 1), "one process for twenty instances");
    let gain = host.parameters(instances[0]).unwrap()[0].id.clone();
    for (n, instance) in instances.iter().enumerate() {
        assert_eq!(
            host.value(*instance, gain.clone()).unwrap(),
            Normalized::new(n as f64 / 32.0),
            "each its own"
        );
    }
    // The render's copy goes; the mix keeps its process.
    for instance in &instances[10..] {
        host.release(*instance).unwrap();
    }
    assert_eq!(host.value(instances[3], gain.clone()).unwrap(), Normalized::new(3.0 / 32.0));
    let again = host.instantiate(plugin_host_fake::gain()).unwrap();
    assert_eq!(children.launched(), 1, "reused, not respawned");
    for instance in instances[..10].iter().chain([&again]) {
        host.release(*instance).unwrap();
    }
    until("the process ending with its last instance", || host.processes() == 0);
    assert_eq!(host.health(plugin_host_fake::gain()), Health::Fine, "let go, not crashed");
}

#[test]
fn a_plug_in_past_the_most_processes_is_refused_until_one_ends() {
    let (host, children) = sandbox_of_at_most(1);
    let gains = twenty_gains(&host);
    let refused = host.instantiate(plugin_host_fake::tone()).unwrap_err();
    assert!(
        matches!(refused, PluginError::LoadFailed { ref why, .. } if why.contains("most plug-in processes (1)")),
        "{refused:?}"
    );
    assert_eq!((children.launched(), host.processes()), (1, 1), "nothing launched past the most");
    for instance in gains {
        host.release(instance).unwrap();
    }
    until("the gains' process ending", || host.processes() == 0);
    host.instantiate(plugin_host_fake::tone()).unwrap();
    assert_eq!((children.launched(), host.processes()), (2, 1));
}

#[test]
fn a_crash_takes_every_instance_in_the_child_and_the_next_starts_a_new_one() {
    let (host, children) = sandbox();
    let (one, two) = (active(&host), active(&host));
    children.crash_last();
    for instance in [one, two] {
        until("the crash being seen", || {
            matches!(host.instance(instance).map(|it| it.lifecycle), Ok(Lifecycle::Crashed { .. }))
        });
    }
    until("the crashed process counted out", || host.processes() == 0);
    let three = active(&host);
    assert_eq!((children.launched(), host.processes()), (2, 1), "a new child for the next");
    assert!(host.parameters(three).is_ok());
}

#[test]
fn the_most_processes_come_from_the_setting_or_the_default() {
    use crate::{MOST_PROCESSES, most_processes_from};
    assert_eq!(most_processes_from(Some("30")), 30);
    assert_eq!(most_processes_from(Some(" 12\n")), 12);
    for unusable in [None, Some(""), Some("0"), Some("many"), Some("-3")] {
        assert_eq!(most_processes_from(unusable), MOST_PROCESSES, "{unusable:?}");
    }
}

#[test]
fn offline_failure_marks_the_first_dry_frame_only() {
    let (host, children) = sandbox();
    let instance = active(&host);
    let mut sound = host.offline_sound(instance, RATE as f32).unwrap();
    let first = host.offline_failure(instance).unwrap();
    let mut rig = rig(&*sound);
    block(&mut rig, &mut *sound, 0, 0.5);
    assert_eq!(first.load(std::sync::atomic::Ordering::Acquire), 0);
    children.crash_last();
    until("the child exiting", || {
        matches!(host.instance(instance).map(|i| i.lifecycle), Ok(Lifecycle::Crashed { .. }))
    });
    for n in 1..5 {
        assert_eq!(block(&mut rig, &mut *sound, n, 0.5), 0.5);
        assert_eq!(first.load(std::sync::atomic::Ordering::Acquire), u64::from(FRAMES) + 1);
    }
}
