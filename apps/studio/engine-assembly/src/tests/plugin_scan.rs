//! Plug-ins found in the background (`plugin_host::PluginCatalog`): a
//! project opens at once, a slot whose plug-in the scan hasn't found yet
//! passes its sound through, asks for its plug-in first and is made as soon
//! as it's found; a render waits for the scan, and is refused, naming the
//! slots, when the scan doesn't end in time. A VST2 whose VST3 the scan
//! hasn't found yet waits the same. The scan here is a fake one, let go by
//! the test.

use super::studio_parts;
use std::{
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use effect_chains::{EffectsAction, Owner};
use effect_making::{EffectStatus, Hosting};
use parameters::{Normalized, Parameter, ParameterId};
use plugin_host::{
    Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, ParameterChange, PluginCatalog, PluginError, PluginHost,
    PluginId, ScanReport, State,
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
    /// How often the host has refused to say what a plug-in is: an error each
    /// time, in the log and the telemetry.
    refused: AtomicUsize,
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
        let (now, _) = self
            .changed
            .wait_timeout_while(now, timeout, |now| *now <= generation && self.scanning())
            .unwrap();
        *now
    }

    fn want(&self, name: &str) {
        self.wanted.lock().unwrap().push(name.to_string());
    }
}

/// The fake host, its plug-ins not found until `scan` is done, as the VST3
/// host finds them: a VST2, which it doesn't play, is no plug-in at all;
/// once found, the fake's gain is also a VST3.
struct Scanning {
    host: Arc<FakeHost>,
    scan: Arc<Scan>,
}

impl Scanning {
    fn found(&self, id: PluginId) -> Result<PluginId, PluginError> {
        match self.scan.scanning() && id.format != Format::Vst {
            true => Err(PluginError::Scanning { id: id.to_string() }),
            false => Ok(as_the_fakes(id)),
        }
    }
}

/// The gain's VST3 is the fake's gain.
fn as_the_fakes(id: PluginId) -> PluginId {
    let gain = plugin_host_fake::gain();
    match id.format == Format::Vst3 && id.id == gain.id {
        true => gain,
        false => id,
    }
}

/// The gain as a VST3.
fn gain_vst3(plugins: &[Descriptor]) -> Option<Descriptor> {
    let gain = plugins.iter().find(|plugin| plugin.id == plugin_host_fake::gain())?;
    Some(Descriptor {
        id: PluginId::new(Format::Vst3, gain.id.id.clone()),
        ..gain.clone()
    })
}

impl PluginHost for Scanning {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        self.host.scan(formats)
    }
    fn plugins(&self) -> Vec<Descriptor> {
        if self.scan.scanning() {
            return Vec::new();
        }
        let mut plugins = self.host.plugins();
        plugins.extend(gain_vst3(&plugins));
        plugins
    }
    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        let described = self.found(id).and_then(|id| self.host.describe(id));
        if described.is_err() {
            self.scan.refused.fetch_add(1, Ordering::SeqCst);
        }
        described
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.host.find(self.found(id).ok()?)
    }
    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        self.host.instantiate(self.found(id)?)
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
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        self.host.set_main_channels(instance, channels)
    }
    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        self.host.set_offline(instance, offline)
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
    engine_holding(scan, &plugin_host_fake::gain(), "CLAP: Gain (Example)")
}

/// An offline engine hosting the fake behind `scan`, with a track holding
/// `processor`, named `name`.
fn engine_holding(scan: &Arc<Scan>, processor: &PluginId, name: &str) -> Engine {
    let host = Arc::new(FakeHost::new());
    // What the scan will have found: hidden by `Scanning` until it's done.
    host.scan(vec![Format::Clap]);
    let sound = Arc::clone(&host);
    let hosting = Hosting {
        host: Arc::new(Scanning {
            host,
            scan: Arc::clone(scan),
        }) as plugin_host::PluginHostRef,
        sound: Box::new(move |instance, rate, _| sound.processor(instance, rate)),
        reloading: None,
        feed: None,
        catalog: Some(Arc::clone(scan) as Arc<dyn PluginCatalog>),
        late_answers: None,
    };
    let engine = studio_parts::start_hosting(
        Config {
            output: Output::Offline,
            ..Config::default()
        },
        Some(hosting),
    )
    .expect("the offline output always opens");
    engine
        .project
        .execute(
            TrackAction::AddTrack {
                track: Track::new(TrackId(1), "Vox"),
            }
            .into(),
        )
        .unwrap();
    let mut block = Block::new("10".to_string(), signal::BlockKind::from_processor(processor, String::new()));
    block.name = name.into();
    let action = ChainAction::AddBlock {
        layer: MAIN.into(),
        block,
        at: None,
    };
    engine
        .project
        .execute(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action,
        }))
        .unwrap();
    engine
}

fn waiting(engine: &Engine) -> bool {
    engine
        .effects()
        .iter()
        .any(|report| matches!(&report.status, EffectStatus::Unavailable { why } if why.is_scanning()))
}

fn ready(engine: &Engine) -> bool {
    engine
        .effects()
        .iter()
        .all(|report| matches!(report.status, EffectStatus::Ready { .. }))
}

#[test]
fn a_slot_waits_on_the_scan_asks_for_its_plug_in_and_is_made_when_it_is_found() {
    let scan = Arc::new(Scan::default());
    let engine = engine(&scan);
    assert!(waiting(&engine), "not found yet: waiting, its sound passing through");
    assert_eq!(
        *scan.wanted.lock().unwrap(),
        ["CLAP: Gain (Example)"],
        "its plug-in asked for first"
    );
    scan.finish();
    // The engine's own thread makes it once the scan says so.
    let began = std::time::Instant::now();
    while !ready(&engine) && began.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    assert!(
        ready(&engine),
        "{:?}",
        engine.effects().into_iter().map(|report| report.status).collect::<Vec<_>>()
    );
}

#[test]
fn a_vst2_waits_on_the_scan_and_is_made_by_its_vst3_when_it_is_found() {
    let scan = Arc::new(Scan::default());
    let engine = engine_holding(&scan, &PluginId::new(Format::Vst, "Gain.vst"), "VST: Gain (Example)");
    assert!(waiting(&engine), "no VST3 found yet: waiting, its sound passing through");
    scan.finish();
    let began = std::time::Instant::now();
    while !ready(&engine) && began.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    assert!(
        ready(&engine),
        "{:?}",
        engine.effects().into_iter().map(|report| report.status).collect::<Vec<_>>()
    );
}

/// An album's song has three plug-ins this machine hasn't: every edit used
/// to log each of them as an error again, thousands in a mix.
#[test]
fn a_plug_in_that_isnt_here_is_refused_once_however_much_is_edited() {
    let scan = Arc::new(Scan::default());
    scan.finish();
    let engine = engine_holding(&scan, &PluginId::new(Format::Clap, "com.example.gone"), "CLAP: Gone");
    let said = engine.effects().into_iter().find_map(|report| match report.status {
        EffectStatus::Unavailable { why } => Some(why.to_string()),
        _ => None,
    });
    assert!(
        said.is_some_and(|why| why.contains("com.example.gone")),
        "the slot still says which plug-in is missing"
    );
    let refused = scan.refused.load(Ordering::SeqCst);
    assert!(refused >= 1, "asked for when its slot was made");
    for n in 2..6 {
        engine
            .project
            .execute(
                TrackAction::AddTrack {
                    track: Track::new(TrackId(n), "Vox"),
                }
                .into(),
            )
            .unwrap();
        let block = Block::new(
            format!("{}", 10 * n),
            signal::BlockKind::from_processor(&plugin_host_fake::gain(), String::new()),
        );
        let action = ChainAction::AddBlock {
            layer: MAIN.into(),
            block,
            at: None,
        };
        engine
            .project
            .execute(ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(TrackId(1)),
                action,
            }))
            .unwrap();
    }
    assert_eq!(engine.effects().len(), 5, "each edit is planned around it");
    assert_eq!(scan.refused.load(Ordering::SeqCst), refused, "and it isn't refused again");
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
    engine
        .wait_for_plugins(Duration::from_secs(30))
        .expect("the scan ended: every slot made");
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
