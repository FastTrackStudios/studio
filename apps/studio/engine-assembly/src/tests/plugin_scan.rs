//! Plug-ins found in the background (`plugin_host::PluginCatalog`): a
//! project opens at once, a slot whose plug-in the scan hasn't found yet
//! silences the strip, asks for its plug-in first and is made as soon
//! as it's found; a render waits for the scan, and is refused, naming the
//! slots, when the scan doesn't end in time. A VST2 whose VST3 the scan
//! hasn't found yet waits the same. The scan here is a fake one, let go by
//! the test.

use super::studio_parts;
use std::{
    collections::BTreeSet,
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
    PluginId, PluginQuery, ScanReport, State,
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
    slow: Option<Slow>,
    done: AtomicBool,
    gain_found: AtomicBool,
    /// The gain is an Audio Unit, known before the scan is done, and no VST3.
    audio_unit: bool,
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
/// once found, the fake's gain is also a VST3, whose state is framed as a
/// VST3's: any other is refused.
struct Scanning {
    host: Arc<FakeHost>,
    scan: Arc<Scan>,
    /// The instances made as the VST3.
    as_vst3: Mutex<BTreeSet<InstanceId>>,
}

impl Scanning {
    fn found(&self, id: PluginId) -> Result<PluginId, PluginError> {
        let known = matches!(id.format, Format::Vst | Format::Au);
        match self.scan.scanning() && !self.scan.gain_found.load(Ordering::SeqCst) && !known {
            true => Err(PluginError::Scanning { id: id.to_string() }),
            false => Ok(as_the_fakes(id)),
        }
    }

    fn is_vst3(&self, instance: InstanceId) -> bool {
        self.as_vst3.lock().unwrap().contains(&instance)
    }
}

/// The gain's VST3 and Audio Unit are the fake's gain.
fn as_the_fakes(id: PluginId) -> PluginId {
    let gain = plugin_host_fake::gain();
    match matches!(id.format, Format::Vst3 | Format::Au) && id.id == gain.id {
        true => gain,
        false => id,
    }
}

/// The gain as a plug-in of `format`.
fn gain_as(format: Format, plugins: &[Descriptor]) -> Option<Descriptor> {
    let gain = plugins.iter().find(|plugin| plugin.id == plugin_host_fake::gain())?;
    Some(Descriptor {
        id: PluginId::new(format, gain.id.id.clone()),
        ..gain.clone()
    })
}

impl PluginHost for Scanning {
    fn scan(&self, formats: Vec<Format>) -> ScanReport {
        self.host.scan(formats)
    }
    fn plugins(&self) -> Vec<Descriptor> {
        let found = self.host.plugins();
        if self.scan.audio_unit {
            return gain_as(Format::Au, &found).into_iter().collect();
        }
        if self.scan.scanning() && !self.scan.gain_found.load(Ordering::SeqCst) {
            return Vec::new();
        }
        found.iter().cloned().chain(gain_as(Format::Vst3, &found)).collect()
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
        if id.format == Format::Clap
            && let Some(slow) = &self.scan.slow
        {
            slow.started.send(()).unwrap();
            slow.go.lock().unwrap().recv_timeout(Duration::from_secs(20)).unwrap();
        }
        let vst3 = id.format == Format::Vst3;
        let instance = self.host.instantiate(self.found(id)?)?;
        if vst3 {
            self.as_vst3.lock().unwrap().insert(instance);
        }
        Ok(instance)
    }
    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.host.release(instance)?;
        if let Some(slow) = &self.scan.slow {
            let _ = slow.released.send(());
        }
        Ok(())
    }
    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        let mut now = self.host.instance(instance)?;
        if self.is_vst3(instance) {
            now.plugin.format = Format::Vst3;
        }
        Ok(now)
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
        let state = self.host.save_state(instance)?;
        Ok(if self.is_vst3(instance) {
            State::vst3(&state.0, &[])
        } else {
            state
        })
    }
    fn set_main_channels(&self, instance: InstanceId, channels: u16) -> Result<plugin_host::Ports, PluginError> {
        self.host.set_main_channels(instance, channels)
    }
    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        self.host.set_offline(instance, offline)
    }
    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        if !self.is_vst3(instance) {
            return self.host.load_state(instance, state);
        }
        let (component, _) = state.vst3_parts().ok_or(PluginError::BadState {
            why: "not a VST3's".into(),
        })?;
        self.host.load_state(instance, State(component.to_vec()))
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
    let mut block = Block::new("10".to_string(), signal::BlockKind::from_processor(processor, String::new()));
    block.name = name.into();
    engine_with(scan, block)
}

/// An offline engine hosting the fake behind `scan`, with a track holding
/// `block`.
fn engine_with(scan: &Arc<Scan>, block: Block) -> Engine {
    let host = Arc::new(FakeHost::new());
    // What the scan will have found: hidden by `Scanning` until it's done.
    host.scan(vec![Format::Clap]);
    let sound = Arc::clone(&host);
    let hosting = Hosting {
        host: Arc::new(Scanning {
            host,
            scan: Arc::clone(scan),
            as_vst3: Mutex::default(),
        }) as plugin_host::PluginHostRef,
        sound: Box::new(move |instance, rate, _| sound.processor(instance, rate)),
        reloading: None,
        feed: None,
        catalog: Some(Arc::clone(scan) as Arc<dyn PluginCatalog>),
        prepare_apart: Some(Arc::new(|_| true)),
        late_answers: None,
        rescan: None,
        offline_failure: None,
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
    if scan.slow.is_some() {
        let mut mix = engine.mix.lock().unwrap();
        mix.preparing = Some(crate::parts::prepare::Loader::new(&engine));
        mix.discovered = true;
    }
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
    assert!(waiting(&engine));
    assert_eq!(engine.pending_or_missing().unwrap(), [(10, "loading · silent until ready".into())]);
    assert!(engine.not_running().unwrap().is_empty());
    assert!(
        engine
            .mix
            .lock()
            .unwrap()
            .loading_strips(&engine.project.state())
            .0
            .contains(&TrackId(1))
    );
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
    assert!(waiting(&engine), "no VST3 found yet");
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

/// The system names its Audio Units at once. A VST2 whose Audio Unit is
/// there still waits: the scan may find its VST3, which goes first.
#[test]
fn a_vst2_with_only_an_audio_unit_is_made_by_it_once_the_scan_is_done() {
    let scan = Arc::new(Scan {
        audio_unit: true,
        ..Scan::default()
    });
    let engine = engine_holding(&scan, &PluginId::new(Format::Vst, "Gain.vst"), "VST: Gain (Example)");
    assert!(waiting(&engine), "its VST3 may still be found");
    scan.finish();
    let began = std::time::Instant::now();
    while !ready(&engine) && began.elapsed() < Duration::from_secs(10) {
        std::thread::yield_now();
    }
    let host = engine.plugin_host().unwrap();
    assert!(
        ready(&engine),
        "{:?}",
        engine.effects().into_iter().map(|report| report.status).collect::<Vec<_>>()
    );
    assert!((0..16).any(|id| host.instance(InstanceId(id)).is_ok()), "made by its Audio Unit");
}

/// A VST2 played by its VST3: its own chunk, given to it live, is turned
/// into the VST3's state; what's done in the VST3's window is kept as the
/// VST3 saves it and comes back so, in this engine's undo and in another.
#[test]
fn a_vst2_played_by_its_vst3_keeps_what_was_done_in_its_window() {
    use base64::Engine as _;
    let scan = Arc::new(Scan::default());
    scan.finish();
    let engine = engine_holding(&scan, &PluginId::new(Format::Vst, "Gain.vst"), "VST: Gain (Example)");
    assert!(ready(&engine));
    let held = |engine: &Engine| {
        let host = engine.plugin_host().unwrap();
        let instance = (0..16).map(InstanceId).find(|instance| host.instance(*instance).is_ok()).unwrap();
        let gain = host.parameters(instance).unwrap().remove(0);
        let value = host.value(instance, gain.id.clone()).unwrap();
        (host, instance, gain, value)
    };
    let block = |engine: &Engine| engine.project.state().effects.block(10).unwrap().2.clone();

    // The VST2's chunk: the fake's own state, in no frame.
    let vst2 = FakeHost::new();
    let made = vst2.instantiate(plugin_host_fake::gain()).unwrap();
    let (_, _, gain, _) = held(&engine);
    let quieter = gain.normalize(-6.0);
    vst2.set_value(made, gain.id.clone(), quieter).unwrap();
    let chunk = base64::engine::general_purpose::STANDARD.encode(vst2.save_state(made).unwrap().0);
    engine
        .project
        .execute(ProjectAction::Effects(EffectsAction {
            owner: Owner::Track(TrackId(1)),
            action: ChainAction::SetBlockState {
                layer: MAIN.into(),
                block: "10".into(),
                state: Some(chunk.clone()),
            },
        }))
        .unwrap();
    let (host, instance, _, value) = held(&engine);
    assert_eq!(value, quieter, "the VST2's chunk is taken by its VST3");

    let ask = |query: PluginQuery| {
        engine
            .run(actions::Request {
                by: session::Author::LOCAL,
                action: actions::Action::PluginQuery(query),
            })
            .unwrap()
    };
    ask(PluginQuery::OpenEditor { slot: 10 });
    host.set_value(instance, gain.id.clone(), gain.normalize(3.0)).unwrap();
    let edited = host.value(instance, gain.id.clone()).unwrap();
    ask(PluginQuery::CloseEditor { slot: 10 });
    assert_ne!(block(&engine).state.as_deref(), Some(chunk.as_str()), "kept");

    let scan = Arc::new(Scan::default());
    scan.finish();
    let again = engine_with(&scan, block(&engine));
    assert_eq!(held(&again).3, edited, "opened again, it's as it was left");

    engine
        .project
        .execute(ProjectAction::History(project::HistoryAction::Undo))
        .unwrap();
    assert_eq!(block(&engine).state, Some(chunk));
    assert_eq!(held(&engine).3, quieter, "undone, it's the VST2's again");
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

#[test]
fn unrelated_scan_progress_does_not_retry_unavailable_slots() {
    for id in [PluginId::new(Format::Clap, "missing"), PluginId::new(Format::Vst, "Gain.vst")] {
        let scan = Arc::new(Scan::default());
        let engine = engine_holding(&scan, &id, "Waiting");
        assert!(waiting(&engine));
        let initial = scan.refused.load(Ordering::SeqCst);
        assert!(initial > 0);
        for _ in 0..22 {
            *scan.generation.lock().unwrap() += 1;
            scan.changed.notify_all();
            // Force a check now, whether or not the watcher coalesces updates.
            assert!(matches!(
                engine.wait_for_plugins(Duration::ZERO),
                Err(RenderError::PluginsLoading { .. })
            ));
        }
        assert_eq!(scan.refused.load(Ordering::SeqCst), initial);
        scan.finish();
        engine.wait_for_plugins(Duration::from_secs(1)).unwrap();
        assert!(!waiting(&engine));
    }
}

#[test]
fn a_final_miss_releases_the_strip_without_remaking_the_insert() {
    use transport::Transport as _;
    let scan = Arc::new(Scan::default());
    let engine = engine_holding(&scan, &PluginId::new(Format::Clap, "missing"), "Absent");
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tone.wav");
    super::loading::tone(&path, 48_000);
    let tone = audio_item::AudioItem::new(path.to_string_lossy().into_owned());
    engine
        .project
        .execute(
            item::ItemAction::AddItem {
                item: tone.item(item::ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
        )
        .unwrap();
    engine
        .transport
        .execute(transport::TransportAction::SetMetronome { on: false })
        .unwrap();
    engine.transport.execute(transport::TransportAction::Play).unwrap();
    let sounds = || {
        let mut samples = Vec::new();
        engine.render_part(4096, &mut samples).unwrap();
        samples.iter().any(|sample| sample.abs() > 0.01)
    };
    assert!(!sounds());
    let made = engine.mix.lock().unwrap().made_effects;
    let described = scan.refused.load(Ordering::SeqCst);
    scan.finish();
    engine.wait_for_plugins(Duration::from_secs(10)).unwrap();
    assert_eq!(engine.mix.lock().unwrap().made_effects, made);
    assert_eq!(scan.refused.load(Ordering::SeqCst), described);
    assert!(!waiting(&engine));
    assert!(sounds());
}

#[test]
fn a_matching_bundle_plays_before_the_rest_of_the_scan_ends() {
    for id in [plugin_host_fake::gain(), PluginId::new(Format::Vst, "Gain.vst")] {
        let scan = Arc::new(Scan::default());
        let engine = engine_holding(&scan, &id, "Gain");
        assert!(waiting(&engine));
        scan.gain_found.store(true, Ordering::SeqCst);
        engine.wait_for_plugins(Duration::ZERO).unwrap();
        assert!(scan.scanning());
        assert!(ready(&engine));
        scan.finish();
    }
}

#[test]
fn scanning_silences_only_the_pending_strip_then_returns_its_sound() {
    use item::{ItemAction, ItemId};
    use transport::Transport as _;
    let scan = Arc::new(Scan::default());
    let engine = engine(&scan);
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("tone.wav");
    super::loading::tone(&path, 48_000);
    let tone = audio_item::AudioItem::new(path.to_string_lossy().into_owned());
    engine
        .project
        .execute(
            ItemAction::AddItem {
                item: tone.item(ItemId(1), TrackId(1), 0.0, 1.0),
            }
            .into(),
        )
        .unwrap();
    // The click is wired straight to the outlet, outside either strip.
    engine
        .transport
        .execute(transport::TransportAction::SetMetronome { on: false })
        .unwrap();
    engine.transport.execute(transport::TransportAction::Play).unwrap();
    let sounds = || {
        let mut samples = Vec::new();
        engine.render_part(4096, &mut samples).unwrap();
        assert!(!samples.is_empty());
        samples.iter().any(|sample| sample.abs() > 0.01)
    };
    assert!(!sounds(), "no dry leak while waiting");
    engine
        .project
        .execute_all(vec![
            TrackAction::AddTrack {
                track: Track::new(TrackId(2), "Other"),
            }
            .into(),
            ItemAction::AddItem {
                item: tone.item(ItemId(2), TrackId(2), 0.0, 1.0),
            }
            .into(),
        ])
        .unwrap();
    assert!(sounds(), "an unrelated strip plays");
    engine.project.execute(TrackAction::RemoveTrack { id: TrackId(2) }.into()).unwrap();
    scan.finish();
    engine.wait_for_plugins(Duration::from_secs(10)).unwrap();
    assert!(engine.mix.lock().unwrap().loading_strips(&engine.project.state()).0.is_empty());
    assert!(engine.pending_or_missing().unwrap().is_empty());
    assert!(sounds(), "the previously pending strip plays after loading");
}

struct Slow {
    started: std::sync::mpsc::Sender<()>,
    go: Mutex<std::sync::mpsc::Receiver<()>>,
    released: std::sync::mpsc::Sender<()>,
}

#[test]
fn a_slow_insert_does_not_hold_the_window_or_another_maker_and_cannot_return_after_removal() {
    use std::sync::mpsc::channel;
    let (started, begins) = channel();
    let (resume, go) = channel();
    let (released, gone) = channel();
    let scan = Arc::new(Scan {
        slow: Some(Slow {
            started,
            go: Mutex::new(go),
            released,
        }),
        ..Default::default()
    });
    scan.finish();
    let engine = engine(&scan);
    begins.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(waiting(&engine));
    let plugin = PluginId::new(Format::Vst3, plugin_host_fake::gain().id);
    let block = Block::new("11".to_owned(), signal::BlockKind::from_processor(&plugin, String::new()));
    let step = |action| {
        engine
            .project
            .execute(ProjectAction::Effects(EffectsAction {
                owner: Owner::Track(TrackId(1)),
                action,
            }))
            .unwrap()
    };
    step(ChainAction::AddBlock {
        layer: MAIN.into(),
        block,
        at: None,
    });
    let start = std::time::Instant::now();
    while !engine
        .effects()
        .iter()
        .any(|report| report.slot == Some(11) && matches!(report.status, EffectStatus::Ready { .. }))
    {
        assert!(start.elapsed() < Duration::from_secs(10));
        std::thread::yield_now();
    }
    assert!(matches!(
        engine.wait_for_plugins(Duration::ZERO),
        Err(RenderError::PluginsLoading { .. })
    ));
    step(ChainAction::RemoveBlock {
        layer: MAIN.into(),
        block: "10".into(),
    });
    resume.send(()).unwrap();
    gone.recv_timeout(Duration::from_secs(10)).unwrap();
    engine.wait_for_plugins(Duration::from_secs(10)).unwrap();
    assert_eq!(engine.effects().len(), 1);
    assert!(ready(&engine));
}
