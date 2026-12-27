//! What the ports of old Studio's render suites share (`old_pdc.rs`,
//! `old_parallel.rs`, `old_sleep.rs`, `old_ahead.rs`, `old_perf.rs`): old
//! Studio's in-process test plug-ins (`PluginInstance`s made by an
//! `FxFactory`) become plug-ins of an in-process host here ([`InProcess`]),
//! each a [`Processor`] the test writes, hosted by the engine exactly as a
//! CLAP plug-in is (`effect_making::Hosting`): described, made, activated,
//! its values set, its latency what the host reports. And songs of audio
//! tracks on generated WAVs in a temp folder, as old Studio's seeded media.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicI64, AtomicU32, AtomicU64, Ordering},
    },
};

use crate::{Config, Engine, Output};
use audio_item::AudioItem;
use effect_chains::{EffectsAction, Owner};
use effect_making::Hosting;
use item::{ItemAction, ItemId};
use parameters::{Normalized, Parameter, ParameterId, Unit};
use plugin_host::{
    AudioPort, Descriptor, EditorToken, Format, Health, Instance, InstanceAction, InstanceId, Latency, Lifecycle, ParameterChange,
    PluginError, PluginHost, PluginId, Ports, ScanReport, State, Tail,
};
use processor::Processor;
use project::{Project as _, ProjectAction};
use track::{Track, TrackAction, TrackId};
use transport::{Transport as _, TransportAction};

pub const RATE: u32 = 48_000;

/// An instance's values (normalized, as `f64` bits) as its sound reads
/// them, and how many times any was set.
pub struct Values {
    values: Vec<AtomicU64>,
    pub sets: AtomicU64,
}

impl Values {
    pub fn get(&self, index: usize) -> f64 {
        self.values
            .get(index)
            .map_or(0.0, |value| f64::from_bits(value.load(Ordering::Relaxed)))
    }
}

/// What a plug-in's sound is made with.
pub struct Making {
    pub values: Arc<Values>,
    /// The longest block it was activated for.
    pub max_frames: u32,
    /// Blocks it has run: its sound counts them.
    pub ran: Arc<AtomicU64>,
    /// Whatever else its sound tells the test.
    pub probe: Arc<AtomicI64>,
}

/// One plug-in the host offers.
pub struct Plug {
    /// Its CLAP id: the block's effect is `clap:<id>`.
    pub id: &'static str,
    pub sound_in: bool,
    pub notes_in: bool,
    /// The latency it reports (its sound may be later or earlier: old
    /// Studio's `Unreported`).
    pub latency: u32,
    /// The tail it reports.
    pub tail: Tail,
    pub parameters: Vec<Parameter>,
    pub make: Box<dyn Fn(Making) -> Box<dyn Processor> + Send + Sync>,
}

impl Plug {
    pub fn new(id: &'static str, latency: u32, make: impl Fn(Making) -> Box<dyn Processor> + Send + Sync + 'static) -> Plug {
        Plug {
            id,
            sound_in: true,
            notes_in: false,
            latency,
            tail: Tail::None,
            parameters: Vec::new(),
            make: Box::new(make),
        }
    }

    /// With values 0 to 1, numbered from 0.
    pub fn with_values(mut self, count: u32) -> Plug {
        self.parameters = (0..count)
            .map(|n| Parameter::new(n, format!("Value {n}"), Unit::Percent, 0.0, 1.0, 0.0))
            .collect();
        self
    }

    /// Ringing on `frames` after its input stops.
    pub fn with_tail(mut self, frames: u32) -> Plug {
        self.tail = Tail::Frames(frames);
        self
    }

    /// Taking notes too.
    pub fn with_notes(mut self) -> Plug {
        self.notes_in = true;
        self
    }

    pub fn effect(&self) -> String {
        format!("clap:{}", self.id)
    }
}

struct Running {
    plug: usize,
    lifecycle: Lifecycle,
    values: Arc<Values>,
    ran: Arc<AtomicU64>,
    probe: Arc<AtomicI64>,
    /// Let go: kept here for what it ran and told, answering nothing.
    released: bool,
    /// Told it's rendered offline.
    offline: bool,
}

/// A host whose plug-ins are this test's processors.
pub struct InProcess {
    plugs: Vec<Plug>,
    running: Mutex<BTreeMap<InstanceId, Running>>,
    next: AtomicU32,
}

impl InProcess {
    pub fn new(plugs: Vec<Plug>) -> Arc<InProcess> {
        Arc::new(InProcess {
            plugs,
            running: Mutex::new(BTreeMap::new()),
            next: AtomicU32::new(1),
        })
    }

    /// The host as the engine takes it.
    pub fn hosting(self: &Arc<InProcess>) -> Hosting {
        let sound = Arc::clone(self);
        Hosting {
            host: Arc::clone(self) as plugin_host::PluginHostRef,
            sound: Box::new(move |instance, _rate, _| sound.sound(instance)),
            reloading: None,
            feed: None,
            catalog: None,
            prepare_apart: None,
            late_answers: None,
            rescan: None,
            offline_failure: None,
        }
    }

    fn sound(&self, instance: InstanceId) -> Result<Box<dyn Processor>, PluginError> {
        let running = self.lock();
        let running = running.get(&instance).ok_or(PluginError::NoSuchInstance { id: instance })?;
        let max_frames = match running.lifecycle {
            Lifecycle::Active { max_frames, .. } | Lifecycle::Processing { max_frames, .. } => max_frames,
            _ => 0,
        };
        Ok((self.plugs[running.plug].make)(Making {
            values: running.values.clone(),
            max_frames,
            ran: running.ran.clone(),
            probe: running.probe.clone(),
        }))
    }

    /// Every instance of plug-in `id` made so far, in the order they were
    /// made.
    pub fn instances_of(&self, id: &str) -> Vec<InstanceId> {
        self.lock()
            .iter()
            .filter(|(_, running)| self.plugs[running.plug].id == id)
            .map(|(instance, _)| *instance)
            .collect()
    }

    /// Whether each instance of plug-in `id` made so far has been let go,
    /// in the order they were made.
    pub fn released(&self, id: &str) -> Vec<bool> {
        self.lock()
            .values()
            .filter(|running| self.plugs[running.plug].id == id)
            .map(|running| running.released)
            .collect()
    }

    /// Whether each instance of plug-in `id` made so far was told it's
    /// rendered offline, in the order they were made.
    pub fn offline(&self, id: &str) -> Vec<bool> {
        self.lock()
            .values()
            .filter(|running| self.plugs[running.plug].id == id)
            .map(|running| running.offline)
            .collect()
    }

    /// Blocks run by every instance of plug-in `id` made so far, in the
    /// order they were made.
    pub fn ran(&self, id: &str) -> Vec<u64> {
        self.lock()
            .values()
            .filter(|running| self.plugs[running.plug].id == id)
            .map(|running| running.ran.load(Ordering::Relaxed))
            .collect()
    }

    /// What every instance of plug-in `id` made so far told its probe, in
    /// the order they were made (`i64::MIN`: nothing yet).
    pub fn probes(&self, id: &str) -> Vec<i64> {
        self.lock()
            .values()
            .filter(|running| self.plugs[running.plug].id == id)
            .map(|running| running.probe.load(Ordering::Relaxed))
            .collect()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, BTreeMap<InstanceId, Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn plug(&self, id: &PluginId) -> Result<usize, PluginError> {
        self.plugs
            .iter()
            .position(|plug| plug.id == id.id && id.format == Format::Clap)
            .ok_or_else(|| PluginError::NoSuchPlugin { id: id.to_string() })
    }

    fn descriptor(plug: &Plug) -> Descriptor {
        let stereo = |name: &str| AudioPort {
            name: name.into(),
            channels: 2,
            main: true,
        };
        Descriptor {
            id: PluginId::new(Format::Clap, plug.id),
            name: plug.id.into(),
            vendor: "old Studio's tests".into(),
            version: "1".into(),
            instrument: !plug.sound_in,
            ports: Ports {
                audio_in: if plug.sound_in { vec![stereo("in")] } else { Vec::new() },
                audio_out: vec![stereo("out")],
                midi_in: plug.notes_in,
                midi_out: false,
            },
            path: None,
            host_extensions: Vec::new(),
        }
    }

    fn with<T>(&self, instance: InstanceId, f: impl FnOnce(&Plug, &mut Running) -> Result<T, PluginError>) -> Result<T, PluginError> {
        let mut running = self.lock();
        let running = running
            .get_mut(&instance)
            .filter(|running| !running.released)
            .ok_or(PluginError::NoSuchInstance { id: instance })?;
        f(&self.plugs[running.plug], running)
    }
}

impl PluginHost for InProcess {
    fn scan(&self, _formats: Vec<Format>) -> ScanReport {
        ScanReport {
            found: self.plugins(),
            ..ScanReport::default()
        }
    }

    fn plugins(&self) -> Vec<Descriptor> {
        self.plugs.iter().map(InProcess::descriptor).collect()
    }

    fn describe(&self, id: PluginId) -> Result<Descriptor, PluginError> {
        Ok(InProcess::descriptor(&self.plugs[self.plug(&id)?]))
    }

    fn find(&self, id: PluginId) -> Option<Descriptor> {
        self.describe(id).ok()
    }

    fn instantiate(&self, id: PluginId) -> Result<InstanceId, PluginError> {
        let plug = self.plug(&id)?;
        let instance = InstanceId(u64::from(self.next.fetch_add(1, Ordering::Relaxed)));
        let values = self.plugs[plug]
            .parameters
            .iter()
            .map(|parameter| AtomicU64::new(parameter.default_position().get().to_bits()))
            .collect();
        self.lock().insert(
            instance,
            Running {
                plug,
                lifecycle: Lifecycle::Inactive,
                values: Arc::new(Values {
                    values,
                    sets: AtomicU64::new(0),
                }),
                ran: Arc::new(AtomicU64::new(0)),
                probe: Arc::new(AtomicI64::new(i64::MIN)),
                released: false,
                offline: false,
            },
        );
        Ok(instance)
    }

    fn release(&self, instance: InstanceId) -> Result<(), PluginError> {
        self.with(instance, |_, running| {
            running.released = true;
            Ok(())
        })
    }

    fn instance(&self, instance: InstanceId) -> Result<Instance, PluginError> {
        self.with(instance, |plug, running| {
            Ok(Instance {
                id: instance,
                plugin: PluginId::new(Format::Clap, plug.id),
                lifecycle: running.lifecycle.clone(),
                latency: Latency(plug.latency),
                tail: plug.tail,
                editor: None,
            })
        })
    }

    fn execute(&self, action: InstanceAction) -> Result<(), PluginError> {
        self.with(action.instance(), |_, running| {
            running.lifecycle = running.lifecycle.apply(&action)?;
            Ok(())
        })
    }

    fn parameters(&self, instance: InstanceId) -> Result<Vec<Parameter>, PluginError> {
        self.with(instance, |plug, _| Ok(plug.parameters.clone()))
    }

    fn value(&self, instance: InstanceId, parameter: ParameterId) -> Result<Normalized, PluginError> {
        self.with(instance, |plug, running| {
            let at = plug
                .parameters
                .iter()
                .position(|p| p.id == parameter)
                .ok_or(PluginError::NoSuchParameter { id: parameter })?;
            Ok(Normalized::new(running.values.get(at)))
        })
    }

    fn set_value(&self, instance: InstanceId, parameter: ParameterId, value: Normalized) -> Result<(), PluginError> {
        self.with(instance, |plug, running| {
            let at = plug
                .parameters
                .iter()
                .position(|p| p.id == parameter)
                .ok_or(PluginError::NoSuchParameter { id: parameter })?;
            running.values.values[at].store(value.get().to_bits(), Ordering::Relaxed);
            running.values.sets.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
    }

    fn value_text(&self, _instance: InstanceId, _parameter: ParameterId, value: Normalized) -> Result<String, PluginError> {
        Ok(format!("{}", value.get()))
    }

    fn text_value(&self, _instance: InstanceId, _parameter: ParameterId, text: String) -> Result<Normalized, PluginError> {
        Ok(Normalized::new(text.parse().unwrap_or(0.0)))
    }

    fn changes(&self, _instance: InstanceId) -> Result<Vec<ParameterChange>, PluginError> {
        Ok(Vec::new())
    }

    fn save_state(&self, instance: InstanceId) -> Result<State, PluginError> {
        self.with(instance, |plug, running| {
            Ok(State(
                (0..plug.parameters.len())
                    .flat_map(|at| running.values.get(at).to_le_bytes())
                    .collect(),
            ))
        })
    }

    /// No layouts of its own: it keeps its ports.
    fn set_main_channels(&self, instance: InstanceId, _channels: u16) -> Result<plugin_host::Ports, PluginError> {
        let plugin = self.instance(instance)?.plugin;
        Ok(self.describe(plugin)?.ports)
    }

    fn set_offline(&self, instance: InstanceId, offline: bool) -> Result<(), PluginError> {
        self.with(instance, |_, running| match running.lifecycle {
            Lifecycle::Inactive => {
                running.offline = offline;
                Ok(())
            }
            _ => Err(PluginError::AlreadyActive),
        })
    }

    fn load_state(&self, instance: InstanceId, state: State) -> Result<(), PluginError> {
        self.with(instance, |_, running| {
            for (at, bytes) in state.0.as_chunks::<8>().0.iter().enumerate() {
                let value = f64::from_le_bytes(*bytes);
                if let Some(slot) = running.values.values.get(at) {
                    slot.store(value.to_bits(), Ordering::Relaxed);
                }
            }
            Ok(())
        })
    }

    fn open_editor(&self, _instance: InstanceId) -> Result<EditorToken, PluginError> {
        Ok(EditorToken(0))
    }

    fn close_editor(&self, _instance: InstanceId) -> Result<(), PluginError> {
        Ok(())
    }

    fn health(&self, _id: PluginId) -> Health {
        Health::Fine
    }

    fn set_blocked(&self, _id: PluginId, _blocked: bool) {}
}

/// A song: its engine, its media folder (removed on drop), and the
/// project actions asked for since it last rendered, applied together
/// (one graph change: the offline graph takes changes only as it renders,
/// and holds a few at a time).
pub struct Song {
    inner: Engine,
    pub folder: PathBuf,
    pending: Mutex<Vec<ProjectAction>>,
}

impl Drop for Song {
    fn drop(&mut self) {
        // Ours, made in `Song::new`.
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub fn write_wav(path: &Path, samples: &[f32]) {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: RATE,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).unwrap();
    for sample in samples {
        writer.write_sample(*sample).unwrap();
    }
    writer.finalize().unwrap();
}

/// The left channel of a rendered WAV file.
pub fn left(wav: &[u8]) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    reader.samples::<f32>().step_by(2).map(Result::unwrap).collect()
}

/// Both channels of a rendered WAV file, interleaved.
pub fn both(wav: &[u8]) -> Vec<f32> {
    let mut reader = hound::WavReader::new(std::io::Cursor::new(wav)).unwrap();
    reader.samples::<f32>().map(Result::unwrap).collect()
}

/// The left channel of a WAV file on disk.
pub fn left_of_file(path: &Path) -> Vec<f32> {
    let mut reader = hound::WavReader::open(path).unwrap();
    let channels = usize::from(reader.spec().channels);
    reader.samples::<f32>().step_by(channels).map(Result::unwrap).collect()
}

impl Song {
    /// An offline engine, `block` frames a block, hosting `host`'s plug-ins,
    /// its media in a fresh temp folder named for `name`.
    pub fn new(name: &str, block: u32, host: Option<&Arc<InProcess>>) -> Song {
        Song::on_workers(name, block, host, None)
    }

    /// [`new`](Self::new), already playing: [`play_from`](Self::play_from)'s
    /// stop and play land on one block, so nothing fades in (play's
    /// fade-in is for what's heard live) and what's heard is the song from
    /// its first frame, as a render is.
    pub fn playing(name: &str, block: u32, host: Option<&Arc<InProcess>>) -> Song {
        let config = Config {
            output: Output::Offline,
            block_frames: block,
            ..Config::default()
        };
        Song::configured(
            name,
            host,
            Config {
                transport: crate::tests::already_playing(&config),
                ..config
            },
        )
    }

    /// [`new`](Self::new), the graph on `workers` threads beside the
    /// real-time one (`None`: as many as suit the machine).
    pub fn on_workers(name: &str, block: u32, host: Option<&Arc<InProcess>>, workers: Option<usize>) -> Song {
        Song::configured(
            name,
            host,
            Config {
                output: Output::Offline,
                block_frames: block,
                workers,
                ..Config::default()
            },
        )
    }

    /// An engine made as `config` says, hosting `host`'s plug-ins, its
    /// media in a fresh temp folder named for `name`.
    pub fn configured(name: &str, host: Option<&Arc<InProcess>>, config: Config) -> Song {
        Song::hosting(name, host.map(InProcess::hosting), config)
    }

    /// [`configured`](Self::configured), its plug-ins hosted through
    /// `hosting`.
    pub fn hosting(name: &str, hosting: Option<Hosting>, config: Config) -> Song {
        let folder = std::env::temp_dir().join(format!("studio-engine-old-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let engine = crate::tests::studio_parts::start_hosting(config, hosting).expect("the offline output always opens");
        // A session, so renders go beside it (`<folder>/Song/Renders`).
        engine.new_session(&folder.join("Song")).expect("a session");
        engine.transport.execute(TransportAction::SetMetronome { on: false }).unwrap();
        Song {
            inner: engine,
            folder,
            pending: Mutex::new(Vec::new()),
        }
    }

    /// The engine, every action asked for applied.
    pub fn engine(&self) -> &Engine {
        let actions = std::mem::take(&mut *self.pending.lock().unwrap_or_else(PoisonError::into_inner));
        if !actions.is_empty() {
            self.inner.project.execute_all(actions).unwrap();
        }
        &self.inner
    }

    pub fn act(&self, action: impl Into<ProjectAction>) {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner).push(action.into());
    }

    /// Track `id` called `name`, in folder `parent`.
    pub fn track(&self, id: u64, name: &str, parent: Option<u64>) {
        self.act(TrackAction::AddTrack {
            track: Track {
                parent: parent.map(TrackId),
                ..Track::new(TrackId(id), name)
            },
        });
    }

    /// An item on track `track` from `at` seconds, playing `audio`.
    pub fn audio(&self, track: u64, item: u64, at: f64, audio: &[f32]) {
        let path = self.folder.join(format!("{item}.wav"));
        write_wav(&path, audio);
        let item = AudioItem::new(path.display().to_string()).item(ItemId(item), TrackId(track), at, audio.len() as f64 / f64::from(RATE));
        self.act(ItemAction::AddItem { item });
    }

    /// Effect `effect` (`clap:…`, `fts:…`) at the end of `owner`'s chain,
    /// as block `id`, holding `values` (by number, normalized).
    pub fn effect(&self, owner: Owner, id: u64, effect: &str, values: &[(u32, f64)]) {
        let processor = PluginId::parse(effect).expect("format:id");
        let mut block = signal::Block::new(id.to_string(), signal::BlockKind::from_processor(&processor, String::new()));
        block.params = values.iter().map(|(n, v)| (n.to_string(), *v)).collect();
        let action = signal::ChainAction::AddBlock {
            layer: signal::MAIN.into(),
            block,
            at: None,
        };
        self.act(ProjectAction::Effects(EffectsAction { owner, action }));
    }

    /// Block `id`'s value `index` (normalized), on `owner`'s chain.
    pub fn set_value(&self, owner: Owner, id: u64, index: u32, value: f64) {
        let action = signal::ChainAction::SetBlockParameter {
            layer: signal::MAIN.into(),
            block: id.to_string(),
            parameter: index.to_string(),
            value,
        };
        self.act(ProjectAction::Effects(EffectsAction { owner, action }));
    }

    pub fn transport(&self, action: TransportAction) {
        // Stopping what's stopped, playing what plays: as asked.
        let _ = self.engine().transport.execute(action);
    }

    /// From `seconds`, playing.
    pub fn play_from(&self, seconds: f64) {
        self.transport(TransportAction::Stop);
        self.transport(TransportAction::Seek { seconds });
        self.transport(TransportAction::Play);
    }

    /// The next `frames` frames, both channels interleaved.
    pub fn render(&self, frames: u64) -> Vec<f32> {
        both(&self.engine().render_wav(frames).unwrap())
    }

    /// The next `frames` frames, the left channel.
    pub fn render_left(&self, frames: u64) -> Vec<f32> {
        left(&self.engine().render_wav(frames).unwrap())
    }
}

/// Where the signal is, sample by sample (old `hits`).
pub fn hits(signal: &[f32]) -> Vec<(usize, f32)> {
    signal
        .iter()
        .enumerate()
        .filter(|(_, s)| s.abs() > 1e-6)
        .map(|(i, s)| (i, *s))
        .collect()
}

/// The largest difference between `a` and `b`, sample for sample.
pub fn worst(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}
