//! Plug-ins found in the background (`plugin_host::PluginCatalog`): a
//! project opens at once, a slot whose plug-in the scan hasn't found yet
//! passes its sound through, asks for its plug-in first and is made as soon
//! as it's found; a render waits for the scan, and is refused, naming the
//! slots, when the scan doesn't end in time. The scan here is a fake one,
//! let go by the test.

use super::studio_parts;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use effect_chains::{EffectsAction, Owner};
use effect_making::{EffectStatus, Hosting};
use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, ParameterChange, PluginCatalog, PluginError, PluginHost, PluginId, ScanReport, State,
};
use plugin_host_fake::FakeHost;
use project::{Project, ProjectAction};
use signal::{Block, ChainAction, MAIN};
use track::{Track, TrackAction, TrackId};

use crate::{Config, Engine, Output, RenderError};

/// A scan going on until the test says it's done: until then, the fake's
/// plug-ins aren't found yet.
#[derive(Default)]
struct Scan {
    done: AtomicBool,
    generation: Mutex<u64>,
    changed: Condvar,
    wanted: Mutex<Vec<String>>,
    /// Whether a render has begun to wait (a wait longer than the
    /// engine's own watcher's), and its signal.
    render_waiting: Mutex<bool>,
    asked: Condvar,
}

/// The engine's watcher waits at most this long at a time; a render, more.
const WATCHER_WAIT: Duration = Duration::from_secs(1);

impl Scan {
    /// Until a render is waiting on the scan.
    fn until_a_render_waits(&self) {
        let waiting = self.render_waiting.lock().unwrap();
        drop(self.asked.wait_while(waiting, |waiting| !*waiting).unwrap());
    }

    fn finish(&self) {
        self.done.store(true, Ordering::SeqCst);
        *self.generation.lock().unwrap() += 1;
        self.changed.notify_all();
    }
}

impl PluginCatalog for Scan {
    fn generation(&self) -> u64 {
        *self.generation.lock().unwrap()
    }

    fn scanning(&self) -> bool {
        !self.done.load(Ordering::SeqCst)
    }

    fn wait(&self, generation: u64, timeout: Duration) -> u64 {
        if timeout > WATCHER_WAIT {
            *self.render_waiting.lock().unwrap() = true;
            self.asked.notify_all();
        }
        let now = self.generation.lock().unwrap();
        let (now, _) = self.changed.wait_timeout_while(now, timeout, |now| *now <= generation && self.scanning()).unwrap();
        *now
    }

    fn want(&self, name: &str) {
        self.wanted.lock().unwrap().push(name.to_string());
    }
}

/// The fake host, its plug-ins not found until `scan` is done.
struct Scanning {
    host: Arc<FakeHost>,
    scan: Arc<Scan>,
}

impl Scanning {
    fn found(&self, id: &PluginId) -> Result<(), PluginError> {
        match self.scan.scanning() {
            true => Err(PluginError::Scanning { id: id.to_string() }),
            false => Ok(()),
        }
    }
}

impl PluginHost for Scanning {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        self.host.scan(formats)
    }
    fn plugins(&self) -> Vec<Descriptor> {
        self.host.plugins()
    }
    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        self.found(&id)?;
        self.host.describe(id)
    }
    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        self.found(&id)?;
        self.host.instantiate(id)
    }
    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.host.release(instance)
    }
    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.host.instance(instance)
    }
    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.host.execute(action)
    }
    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.host.parameters(instance)
    }
    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.host.value(instance, parameter)
    }
    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.host.set_value(instance, parameter, value)
    }
    fn value_text(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        self.host.value_text(instance, parameter, value)
    }
    fn text_value(&self, instance: InstanceId, parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        self.host.text_value(instance, parameter, text)
    }
    fn changes(&self, instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        self.host.changes(instance)
    }
    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.host.save_state(instance)
    }
    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.host.load_state(instance, state)
    }
    fn open_editor(&self, instance: InstanceId) -> Result<EditorToken, PluginError> {
        self.host.open_editor(instance)
    }
    fn close_editor(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.host.close_editor(instance)
    }
    fn health(&self, id: PluginId) -> Health {
        self.host.health(id)
    }
    fn set_blocked(&self, id: PluginId, blocked: bool) {
        self.host.set_blocked(id, blocked);
    }
}

/// An offline engine hosting the fake behind `scan`, with a track holding
/// the fake's gain (named as REAPER names a plug-in).
fn engine(scan: &Arc<Scan>) -> Engine {
    let host = Arc::new(FakeHost::new());
    let sound = Arc::clone(&host);
    let hosting = Hosting {
        host: Arc::new(Scanning { host, scan: Arc::clone(scan) }) as plugin_host::PluginHostRef,
        sound: Box::new(move |instance, rate| sound.processor(instance, rate)),
        reloading: None,
        feed: None,
        catalog: Some(Arc::clone(scan) as Arc<dyn PluginCatalog>),
        late_answers: None,
    };
    let engine = studio_parts::start_hosting(Config { output: Output::Offline, ..Config::default() }, Some(hosting)).expect("the offline output always opens");
    engine.project.execute(TrackAction::AddTrack { track: Track::new(TrackId(1), "Vox") }.into()).unwrap();
    let processor = plugin_host_fake::gain();
    let mut block = Block::new("10".to_string(), signal::BlockKind::from_processor(&processor, String::new()));
    block.name = "CLAP: Gain (Example)".into();
    let action = ChainAction::AddBlock { layer: MAIN.into(), block, at: None };
    engine.project.execute(ProjectAction::Effects(EffectsAction { owner: Owner::Track(TrackId(1)), action })).unwrap();
    engine
}

fn waiting(engine: &Engine) -> bool {
    engine.effects().iter().any(|report| matches!(&report.status, EffectStatus::Unavailable { why } if why.is_scanning()))
}

fn ready(engine: &Engine) -> bool {
    engine.effects().iter().all(|report| matches!(report.status, EffectStatus::Ready { .. }))
}

#[test]
fn a_slot_waits_on_the_scan_asks_for_its_plug_in_and_is_made_when_it_is_found() {
    let scan = Arc::new(Scan::default());
    let engine = engine(&scan);
    assert!(waiting(&engine), "not found yet: waiting, its sound passing through");
    assert_eq!(*scan.wanted.lock().unwrap(), ["CLAP: Gain (Example)"], "its plug-in asked for first");
    scan.finish();
    // The engine's own thread makes it once the scan says so.
    let began = std::time::Instant::now();
    while !ready(&engine) && began.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    assert!(ready(&engine), "{:?}", engine.effects().into_iter().map(|report| report.status).collect::<Vec<_>>());
}

#[test]
fn a_render_waits_for_the_scan_and_hears_the_plug_in() {
    let scan = Arc::new(Scan::default());
    let engine = engine(&scan);
    let finishing = Arc::clone(&scan);
    let finisher = std::thread::spawn(move || {
        finishing.until_a_render_waits();
        finishing.finish();
    });
    engine.wait_for_plugins(Duration::from_secs(30)).expect("the scan ended: every slot made");
    finisher.join().unwrap();
    assert!(ready(&engine));
}

#[test]
fn a_render_is_refused_naming_the_slots_when_the_scan_doesnt_end_in_time() {
    let scan = Arc::new(Scan::default());
    let engine = engine(&scan);
    match engine.wait_for_plugins(Duration::from_millis(100)) {
        Err(RenderError::PluginsLoading { slots }) => assert_eq!(slots, ["CLAP: Gain (Example)"]),
        other => panic!("{other:?}"),
    }
}
