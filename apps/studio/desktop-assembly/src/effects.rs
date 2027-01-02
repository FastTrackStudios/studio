//! Studio's built-in effects and instruments, and CLAP hosting: the
//! [`effect_making::BuiltIns`] Studio's assembly gives the engine
//! ([`crate::built_in_effects`]). Moved out of `studio-engine`'s
//! `effects.rs` as it was (the engines' arms of its registry, their
//! parameter lists, `clap`), so an app without them (Ignition) links none
//! of their DSP. The assembly names the implementations; `studio-engine`'s
//! tests include this file (`tests/studio_parts`) to make their engines as
//! Studio does.
//!
//! | id | what | takes |
//! |---|---|---|
//! | `fts:reverb` | `reverb-engine` | sound |
//! | `fts:delay` | `delay-engine` | sound |
//! | `fts:eq` | `eq-engine` (one stage of the FTS EQ) | sound |
//! | `fts:comp`, `fts:de-esser`, `fts:gate`, `fts:limiter` | `comp-engine`, `deesser-engine`, `gate-engine` (Classic or Drum, keyed by a send into its track's channels 3/4), `limiter-engine` | sound |
//! | `fts:bass-channel` | `bass-channel-engine`, optional custom microphone files in slot state | sound |
//! | `fts:saturation` | `saturation-engine` (the profiled saturator) | sound |
//! | `fts:modulation` | `modulation-engine` (chorus, flanger, vibrato, tremolo, wah) | sound |
//! | `fts:pitch` | `pitch-engine` (PSOLA, WSOLA, granular, spectral); latency the longest engine's | sound |
//! | `fts:unison` | `unison-engine`: two to eight detuned, spread, delayed voices around the dry centre (FTS Unison), late by its engine | sound |
//! | `fts:transient` | `transient-engine` | sound |
//! | `fts:mic-modeling` | `mic-modeling-engine`; its models from `$FTS_MIC_MODELS` (else `fts/mic-models` under the data folder), unavailable without them | sound |
//! | `fts:drum-trigger` | `drum-trigger-engine`: its sound through, a note at each hit on its `midi` out (its track's MIDI, sent on by MIDI sends), late by how late it finds a hit | sound |
//! | `fts:note-transpose`, `fts:note-velocity`, `fts:note-scale`, `fts:note-chord`, `fts:note-length`, `fts:arpeggiator`, `fts:note-repeat`, `fts:note-echo`, `fts:note-random`, `fts:note-filter` | `note-effects-engine`: its track's notes changed on their way to the instrument, no sound | notes |
//! | `fts:nam` | `nam-engine`; the slot's state is the capture's `.nam` path | sound |
//! | `fts:amp-sim` | `amp-sim-engine`; the slot's state is its rig (`amp_sim::Rig` as JSON: an amp capture and maybe a cabinet IR) | sound |
//! | `fts:synth` | `synth-engine`, its native oscillator | MIDI |
//! | `fts:sampler` | `sampler-engine`; the slot's state is the instrument's `library.styx` path | MIDI |
//! | `fts:guide` | `guide-instrument`: the guide's click, count and cue notes; the slot's state is an FTS-GUIDE sample folder, or none for old Studio's synthesized kit | MIDI |
//!
//! Every engine's parameters are its contract's (`reverb::parameters()`, …),
//! by their number in its list.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use effect_making::{BuiltIns, Hosting, Made, Making, Unmade, Values, slot_values};
use project_graph::Takes;

/// The effects with an engine of their own that take sound.
pub const ENGINES: &[&str] = &[
    "reverb",
    "delay",
    "eq",
    "comp",
    "de-esser",
    "gate",
    "bass-channel",
    "limiter",
    "master-limiter",
    "saturation",
    "modulation",
    "pitch",
    "unison",
    "pitch-correction",
    "transient",
    "bass-enhancer",
    "mic-modeling",
    "drum-trigger",
    "nam",
    "amp-sim",
];

/// The instruments: MIDI in.
pub const INSTRUMENTS: &[&str] = &["synth", "sampler", "layers", "guide"];

/// The built-ins that follow the transport: each has a `timeline` input of
/// its own (a synced reverb decay or pre-delay, a synced delay time, a
/// synced tremolo or wah, synced compressor timing or a saturation XLFO).
pub const FOLLOW_THE_TRANSPORT: &[&str] = &["reverb", "delay", "modulation", "comp", "saturation", "pitch-correction"];

/// The built-ins that put out MIDI: each has a `midi` output, part of its
/// track's MIDI (and so sent on by the track's MIDI sends).
pub const PUT_OUT_MIDI: &[&str] = &["drum-trigger"];

/// The built-ins with a `key` input (a sidechain): a send into their
/// track's channels 3 and up goes there.
pub const TAKE_A_KEY: &[&str] = &["gate", "eq", "comp", "de-esser", "saturation"];

/// Studio's built-in effects and instruments, and CLAP hosting.
#[derive(Default, Clone)]
pub struct StudioEffects<const OFFLINE: bool = false> {
    /// Told how each instrument's loading goes.
    loading: Option<TellLoading>,
    sampler_placement: Option<std::sync::Arc<effect_making::SamplerPlacement>>,
}

/// How a sampled instrument's loading goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Loading {
    Started,
    /// It's in, and sounds.
    Done,
    Failed(String),
}

/// Told how the instrument in that file's loading goes, from the thread that
/// loads it.
pub type TellLoading = Arc<dyn Fn(&Path, Loading) + Send + Sync>;

/// Studio's built-ins, as the engine is given them.
#[must_use]
pub fn all() -> Arc<dyn BuiltIns> {
    Arc::new(StudioEffects::<false>::default())
}

/// [`all`], `loading` told how each instrument's loading goes.
#[must_use]
pub fn telling(loading: TellLoading) -> Arc<dyn BuiltIns> {
    Arc::new(StudioEffects::<false> {
        loading: Some(loading),
        ..Default::default()
    })
}

/// The built-ins' parameter lists, by name: `None` for a name that has none.
type Listed = Mutex<BTreeMap<String, Option<Arc<Vec<parameters::Parameter>>>>>;

/// Each built-in's list, made once: they never change, and making one
/// (its names and choices written out) was half of following a project
/// (going to another song of a setlist took 120 ms of it).
// layout:allow(static) a memo of the built-ins' constant parameter lists, made once each, never changed
static LISTED: std::sync::LazyLock<Listed> = std::sync::LazyLock::new(Mutex::default);

pub(crate) fn made_list(name: &str) -> Option<Vec<parameters::Parameter>> {
    Some(match name {
        "reverb" => reverb::parameters(),
        "delay" => delay::parameters(),
        "eq" => eq::parameters(),
        "comp" => comp::parameters(),
        "de-esser" => deesser::parameters(),
        "gate" => gate::parameters(),
        "bass-channel" => bass_channel::parameters(),
        "limiter" => limiter::parameters(),
        "master-limiter" => limiter::master_parameters(),
        "saturation" => saturation::parameters(),
        "modulation" => modulation::parameters(),
        "pitch" => pitch::parameters(),
        "unison" => unison::parameters(),
        "pitch-correction" => pitch_correction::parameters(),
        "transient" => transient::parameters(),
        "bass-enhancer" => bass_enhancer::parameters(),
        "mic-modeling" => mic_modeling::parameters(),
        "drum-trigger" => drum_trigger::parameters(),
        "nam" => nam::parameters(),
        "amp-sim" => amp_sim::parameters(),
        "synth" => synth::parameters(),
        "sampler" => sampler::parameters(),
        // Everything it can be set to is in its state.
        "layers" => Vec::new(),
        _ => return note_effects::NoteEffect::named(name).map(note_effects::NoteEffect::parameters),
    })
}

impl<const OFFLINE: bool> BuiltIns for StudioEffects<OFFLINE> {
    fn for_sampler(&self, placement: std::sync::Arc<effect_making::SamplerPlacement>) -> Option<effect_making::BuiltInsRef> {
        Some(Arc::new(Self {
            sampler_placement: Some(placement),
            ..self.clone()
        }))
    }

    fn offline(&self) -> Option<effect_making::BuiltInsRef> {
        Some(Arc::new(StudioEffects::<true> {
            loading: self.loading.clone(),
            sampler_placement: None,
        }))
    }

    fn names(&self) -> Vec<&'static str> {
        let notes = note_effects::NoteEffect::ALL.map(note_effects::NoteEffect::name);
        ENGINES
            .iter()
            .chain(&["synth", "sampler", "layers"])
            .copied()
            .chain(notes)
            .collect()
    }

    fn parameters(&self, name: &str) -> Option<Arc<Vec<parameters::Parameter>>> {
        let mut memo = LISTED.lock().unwrap_or_else(PoisonError::into_inner);
        memo.entry(name.to_owned()).or_insert_with(|| made_list(name).map(Arc::new)).clone()
    }

    fn takes(&self, name: &str) -> Option<Takes> {
        if matches!(name, "eq" | "saturation" | "pitch-correction" | "bass-enhancer") {
            Some(Takes::AudioWithMidiTap)
        } else if INSTRUMENTS.contains(&name) {
            Some(Takes::Midi)
        } else if ENGINES.contains(&name) {
            Some(Takes::Audio)
        } else {
            note_effects::NoteEffect::named(name).map(|_| Takes::Notes)
        }
    }

    fn chain_names(&self) -> Vec<&'static str> {
        signal_dsp::blocks::names().collect()
    }

    fn chain_parameters(&self, name: &str, algorithm: Option<&str>) -> Option<Vec<&'static str>> {
        signal_dsp::blocks::parameter_ids(name, algorithm)
    }

    fn chain_numbered(&self, chain: &signal::Chain) -> Option<usize> {
        super::signal::numbered(chain)
    }

    fn chain_listed(&self, chain: &signal::Chain) -> Vec<effect_making::ChainParameter> {
        super::signal::listed(chain).unwrap_or_default()
    }

    fn reads_old(&self, name: &str, algorithm: Option<&str>, key: &str) -> bool {
        signal_dsp::legacy::reads(name, algorithm, key)
    }

    fn midi_out(&self, name: &str) -> bool {
        PUT_OUT_MIDI.contains(&name)
    }

    fn key_in(&self, name: &str) -> bool {
        TAKE_A_KEY.contains(&name)
    }

    fn make(&self, name: &str, block: &signal::Block, making: Making) -> Result<Made, Unmade> {
        if OFFLINE && name == "saturation" {
            return offline_saturation(making);
        }
        built_in(name, block, making, self.loading.as_ref(), self.sampler_placement.as_ref())
    }

    fn chain(&self, chain: &signal::Chain, making: Making) -> Result<Made, String> {
        super::signal::chain(chain, making)
    }

    fn patches(
        &self,
        patches: &signal::Patches,
        making: Making,
        make_block: effect_making::MakeBlock,
    ) -> Result<effect_making::MadePatches, signal::PatchesError> {
        super::signal::patches(patches, making, make_block)
    }

    fn host(&self, folders: Vec<PathBuf>, rendering: effect_making::Rendering) -> Option<Hosting> {
        let host = clap_host::ClapHost::new(clap_host::Setup {
            folders: plugin_scan::tested::readable(folders),
            helper: Some(scan_helper()),
            // Editors in windows of the engine's own (none on macOS yet: its
            // windows need the process's main thread).
            editors: clap_host::main_thread::Editors {
                floating: !cfg!(target_os = "macos"),
                windows: Some(Arc::new(plugin_window::OnDemand::default())),
                main_loop: None,
            },
            actions: None,
            offline: rendering == effect_making::Rendering::Offline,
        });
        plugin_instance::hosted::install_loader(host.loader());
        let mut vst = self::vst3_folders();
        for folder in host.folders() {
            if !vst.contains(folder) {
                vst.push(folder.clone());
            }
        }
        Some(routed(&host, vst, scan_cache(), rendering, true))
    }
}

/// One offline command. Wait for discovery on lookup, without starting
/// the library or persisting a scan.
pub fn offline_host(folders: Vec<PathBuf>) -> Hosting {
    let clap = clap_host::ClapHost::new(clap_host::Setup {
        folders: plugin_scan::tested::readable(folders),
        helper: Some(scan_helper()),
        offline: true,
        ..Default::default()
    });
    routed(&clap, vst3_folders(), None, effect_making::Rendering::Offline, false)
}

/// Every format's host behind the router (`plugin-router`), for a mix:
/// CLAP, VST3 and (on macOS) Audio Units each with a host in the engine,
/// and the sandbox (`plugin-sandbox`, a `sandboxed-plugin` per plug-in)
/// taking all three: a third-party plug-in in a mix runs in a sandbox of
/// its own unless it's placed in the engine (or asks for a host extension
/// the sandbox doesn't forward). VST3 plug-ins are found out of process
/// (`plugin-scan`, remembered in `cache` between runs: a bundle unchanged
/// since is not read again), CLAP ones by `clap-scan`, Audio Units through
/// AudioToolbox's list (which reads no plug-in's code). REAPER's JSFX
/// (`js:`, `jsfx-host`) run in the engine, found in REAPER's `Effects`
/// folders by their headers.
///
/// With `background`, the CLAP and VST3 scans start now on a thread of
/// their own (both remembered in `cache`) and what they find is usable as
/// it's found (the hosting's [`catalog`](Hosting::catalog)); without, the
/// first look-up of each format waits for its whole scan.
pub fn routed(
    clap: &clap_host::ClapHost,
    vst3_folders: Vec<PathBuf>,
    cache: Option<PathBuf>,
    rendering: effect_making::Rendering,
    background: bool,
) -> Hosting {
    use plugin_host::Format;
    use plugin_router::{Backend, PluginRouter, Sandbox};
    let program = helper("sandboxed-plugin");
    let scan = Arc::new(plugin_scan::ScanCatalog::new(plugin_scan::Setup {
        program: program.clone(),
        folders: vec![(Format::Vst3, vst3_folders.clone()), (Format::Clap, clap.folders().to_vec())],
        cache,
        timeout: std::time::Duration::from_secs(30),
        turn: Some(scan_turn()),
    }));
    let finding = scan.clone();
    let vst3 = vst3_host::Vst3Host::new(vst3_host::Setup {
        folders: vst3_folders,
        editors: true,
        windows: Some(Arc::new(plugin_window::OnDemand::default())),
        find: Some(Arc::new(move || finding.scan(Format::Vst3))),
        main_loop: None,
        offline: matches!(rendering, effect_making::Rendering::Offline),
    });
    let scanning = background.then(|| {
        clap.begin_scan();
        vst3.begin_scan();
        let (clap_some, clap_whole, vst3_some, vst3_whole) = (clap.clone(), clap.clone(), vst3.clone(), vst3.clone());
        scan.in_background(vec![
            plugin_scan::Taking {
                format: Format::Clap,
                some: Box::new(move |found| drop(clap_some.adopt_some(found.clone()))),
                whole: Box::new(move |found| drop(clap_whole.end_scan(found))),
            },
            plugin_scan::Taking {
                format: Format::Vst3,
                some: Box::new(move |found| drop(vst3_some.adopt_some(found.clone()))),
                whole: Box::new(move |found| drop(vst3_whole.end_scan(found))),
            },
        ]) as Arc<dyn plugin_host::PluginCatalog>
    });
    let refresh = {
        let (clap, vst3) = (clap.clone(), vst3.clone());
        move |folders: Vec<PathBuf>, retry: Option<PathBuf>| {
            let folders = plugin_scan::tested::readable(folders);
            let mut vst = self::vst3_folders();
            for folder in &folders {
                if !vst.contains(folder) {
                    vst.push(folder.clone());
                }
            }
            let mut report = clap.end_scan(scan.rescan(Format::Clap, &folders, retry.as_deref()));
            let other = vst3.end_scan(scan.rescan(Format::Vst3, &vst, retry.as_deref()));
            report.found.extend(other.found);
            report.failed.extend(other.failed);
            report.blocked.extend(other.blocked);
            report
        }
    };
    let mut in_the_engine = vec![
        (
            Format::Clap,
            Backend {
                host: Arc::new(clap.clone()),
                sound: Arc::new(clap.clone()),
                reloading: Some(Arc::new(clap.clone())),
                feed: Some(Arc::new(clap.clone())),
            },
        ),
        (
            Format::Vst3,
            Backend {
                host: Arc::new(vst3.clone()),
                sound: Arc::new(vst3.clone()),
                reloading: Some(Arc::new(vst3)),
                feed: None,
            },
        ),
    ];
    #[cfg(target_os = "macos")]
    {
        let au = au_host::AuHost::new(au_host::Setup {
            editors: false,
            shown: None,
        });
        in_the_engine.push((
            Format::Au,
            Backend {
                host: Arc::new(au.clone()),
                sound: Arc::new(au.clone()),
                reloading: Some(Arc::new(au)),
                feed: None,
            },
        ));
    }
    // REAPER's JSFX, from its Effects folders: in the engine (the sandbox
    // doesn't take them; their code is a file's text, compiled by EEL2).
    // Never on a phone: iOS stops an app that runs code it wrote itself.
    #[cfg(not(target_os = "ios"))]
    {
        let jsfx = jsfx_host::JsfxHost::new(jsfx_folders());
        in_the_engine.push((
            Format::Js,
            Backend {
                host: Arc::new(jsfx.clone()),
                sound: Arc::new(jsfx),
                reloading: None,
                feed: None,
            },
        ));
    }
    // What the sandbox describes plug-ins by: every format's host here.
    let catalog = PluginRouter::new(plugin_router::Setup {
        formats: in_the_engine.clone(),
        sandbox: None,
        purpose: plugin_host::Purpose::Mix,
    });
    // Off this thread: a temporary folder can hold any number of files.
    // Without the thread they stay for the next start.
    let _ = std::thread::Builder::new()
        .name("sandbox leftovers".into())
        .spawn(|| plugin_sandbox::remove_leftovers(&regions_folder()));
    let sandbox = plugin_sandbox::SandboxHost::new(plugin_sandbox::Setup {
        launch: Arc::new(plugin_sandbox::launch::Program {
            program,
            offline: rendering == effect_making::Rendering::Offline,
        }),
        catalog: Arc::new(catalog),
        wait: match rendering {
            effect_making::Rendering::Live => plugin_sandbox::Wait::Live {
                deadline: std::time::Duration::from_millis(3),
            },
            effect_making::Rendering::Offline => plugin_sandbox::Wait::Offline,
        },
        answer_within: std::time::Duration::from_secs(10),
        regions: regions_folder(),
        actions: None,
        // One process per plug-in in use, a render's copy of the mix sharing
        // the mix's: past this, a plug-in plays a stand-in.
        most_processes: plugin_sandbox::most_processes_from(std::env::var(plugin_sandbox::PROCESSES_SETTING).ok().as_deref()),
    });
    let router = PluginRouter::new(plugin_router::Setup {
        formats: in_the_engine,
        sandbox: Some(Sandbox {
            backend: Backend {
                host: Arc::new(sandbox.clone()),
                sound: Arc::new(sandbox.clone()),
                reloading: Some(Arc::new(sandbox.clone())),
                feed: Some(Arc::new(sandbox.clone())),
            },
            formats: vec![Format::Clap, Format::Vst3, Format::Au],
        }),
        purpose: plugin_host::Purpose::Mix,
    });
    let sound = router.clone();
    let placement = router.clone();
    Hosting {
        prepare_apart: Some(Arc::new(move |id| {
            use plugin_host::Placing as _;
            placement
                .placement(id.clone(), plugin_host::Purpose::Mix)
                .is_ok_and(|p| p.placement == plugin_host::Placement::Sandboxed)
        })),
        host: Arc::new(architect::Traced(router.clone())),
        sound: Box::new(move |instance, rate, rendering| match rendering {
            effect_making::Rendering::Live => plugin_audio::PluginSound::sound(&sound, instance, rate),
            effect_making::Rendering::Offline => plugin_audio::PluginSound::offline_sound(&sound, instance, rate),
        }),
        reloading: Some(Arc::new(architect::Traced(router.clone()))),
        feed: Some(Arc::new(architect::Traced(router.clone()))),
        rescan: Some(Arc::new(refresh)),
        offline_failure: Some(Arc::new(move |id| plugin_audio::PluginSound::offline_failure(&router, id))),
        catalog: scanning,
        late_answers: Some(Arc::new(move || sandbox.late_total())),
    }
}

/// Where JSFX are for this user: `FTS_JSFX_PATH`'s folders, then REAPER's
/// `Effects` folders (`jsfx_host::folders::standard`).
#[cfg(not(target_os = "ios"))]
pub fn jsfx_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    let appdata = std::env::var_os("APPDATA").map(PathBuf::from);
    plugin_scan::tested::readable(jsfx_host::folders::standard(
        &|name| std::env::var(name).ok(),
        home.as_deref(),
        appdata.as_deref(),
    ))
}

/// The platform's VST3 folders and `VST3_PATH`'s, for this user.
pub fn vst3_folders() -> Vec<PathBuf> {
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from);
    plugin_scan::tested::readable(plugin_scan::standard_folders(
        plugin_host::Format::Vst3,
        &|name| std::env::var(name).ok(),
        home.as_deref(),
    ))
}

/// The file every program's scan on this machine takes turns by: in the
/// session's own folder, or the system's temporary one. Tests take turns
/// among themselves, not with the person's Studio.
fn scan_turn() -> PathBuf {
    let folder = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|folder| folder.is_dir());
    let name = if plugin_scan::tested::in_a_test() {
        "fts-plugin-scan-tests.lock"
    } else {
        "fts-plugin-scan.lock"
    };
    folder.unwrap_or_else(std::env::temp_dir).join(name)
}

/// Where the scan is remembered for this user; nowhere in a test.
fn scan_cache() -> Option<PathBuf> {
    if plugin_scan::tested::in_a_test() {
        return None;
    }
    let env = |name: &str| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|path| !path.as_os_str().is_empty())
    };
    scan_cache_in(
        cfg!(target_os = "macos"),
        env("XDG_CACHE_HOME"),
        env("HOME").or_else(|| env("LOCALAPPDATA")),
    )
}

/// The scan's cache file: the platform's cache folder for the user, under
/// Studio's name (`~/Library/Caches` on macOS, `XDG_CACHE_HOME` or
/// `~/.cache` elsewhere). `None` with no home to put it in. Named by its
/// revision: two builds of Studio that read plug-ins differently each keep
/// their own, rather than throw the other's away at every start.
fn scan_cache_in(macos: bool, xdg_cache: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    let folder = if macos {
        home?.join("Library/Caches")
    } else {
        xdg_cache.or_else(|| home.map(|home| home.join(".cache")))?
    };
    Some(
        folder
            .join("FastTrackStudio")
            .join(format!("plugin-scan-{}.json", plugin_scan::CACHE_REVISION)),
    )
}

/// Where a sandboxed plug-in's blocks are shared: memory, where the
/// system has a folder of it.
fn regions_folder() -> PathBuf {
    let memory = Path::new("/dev/shm");
    if memory.is_dir() {
        memory.to_path_buf()
    } else {
        std::env::temp_dir()
    }
}

/// CLAP plug-ins hosted by `host` (`clap-host`).
pub fn clap(host: &clap_host::ClapHost) -> Hosting {
    let sound = host.clone();
    Hosting {
        host: Arc::new(architect::Traced(host.clone())),
        sound: Box::new(move |instance, _rate, _rendering| sound.processor(instance)),
        reloading: Some(Arc::new(architect::Traced(host.clone()))),
        feed: Some(Arc::new(host.clone())),
        catalog: None,
        prepare_apart: None,
        late_answers: None,
        rescan: None,
        offline_failure: None,
    }
}

/// The scan's helper (`clap-scan`): beside this program, or one folder up
/// (cargo puts tests in `deps/`).
pub fn scan_helper() -> PathBuf {
    helper("clap-scan")
}

/// A helper program the engine runs (`clap-scan`, `sandboxed-plugin`):
/// beside this program, or one folder up (cargo puts tests in `deps/`).
fn helper(name: &str) -> PathBuf {
    let name = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let here = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_default();
    let beside = here.join(&name);
    match (beside.exists(), here.parent()) {
        (false, Some(up)) if up.join(&name).exists() => up.join(&name),
        _ => beside,
    }
}

/// An engine made from its `(controller, processor)` pair: its processor,
/// and its slot's values all set through the controller every time (a value
/// taken off goes back to the contract's default). A controller that hands
/// new chains over by command can be busy: that change is dropped, and the
/// slot's next change sends all again. `collect` frees what came back.
macro_rules! made {
    ($pair:expr) => {{ made!($pair, fed_by None) }};
    ($pair:expr, fed_by $feeds:expr) => {{
        let (controller, processor) = $pair;
        let most_latency = processor::Processor::latency(&processor);
        return Ok(Made {
            compressor_meters: None,
            feeds: $feeds,
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                None
            }),
            most_latency,
            collect: Box::new(|| {}),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        });
    }};
    ($pair:expr, collect) => {{ made!($pair, collect, |_| None) }};
    ($pair:expr, collect, $feeds:expr) => {{
        let (controller, processor) = $pair;
        let controller = std::sync::Arc::new(controller);
        let kept = std::sync::Arc::clone(&controller);
        let most_latency = processor::Processor::latency(&processor);
        return Ok(Made {
            compressor_meters: None,
            feeds: ($feeds)(&controller),
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                controller.collect();
                None
            }),
            most_latency,
            collect: Box::new(move || {
                kept.collect();
            }),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        });
    }};
    // An engine whose latency follows its values: its controller says the
    // latency they ask for, and the most it can be.
    ($pair:expr, latency_collect) => {{ made!($pair, latency_collect, fed_by None) }};
    ($pair:expr, latency_collect, fed_by $feeds:expr) => {{
        let (controller, processor) = $pair;
        let controller = std::sync::Arc::new(controller);
        let kept = std::sync::Arc::clone(&controller);
        let most_latency = controller.most_latency();
        return Ok(Made {
            compressor_meters: None,
            feeds: $feeds,
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                controller.collect();
                Some(controller.latency())
            }),
            most_latency,
            collect: Box::new(move || {
                kept.collect();
            }),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        });
    }};
    ($pair:expr, latency) => {{ made!($pair, latency, |_| None, |_| None) }};
    // One a panel reads while it plays: its compressor meters, its feeds.
    ($pair:expr, latency, $reader:expr, $feeds:expr) => {{
        let (controller, processor) = $pair;
        let most_latency = controller.most_latency();
        return Ok(Made {
            compressor_meters: ($reader)(&controller),
            feeds: ($feeds)(&controller),
            processor: Box::new(processor),
            parameters: Box::new(move |values: &Values| {
                #[allow(clippy::let_unit_value)]
                let _ = controller.set_all(slot_values(values));
                Some(controller.latency())
            }),
            most_latency,
            collect: Box::new(|| {}),
            chords: None,
            state: None,
            strike: None,
            instance: None,
        });
    }};
}

/// What an effect's panel draws, `feeds` of its `reader`.
fn read_by_panel<R: Send + Sync + 'static>(
    reader: R,
    feeds: impl Fn(&R) -> Vec<(String, Vec<f64>)> + Send + Sync + 'static,
) -> Option<effect_making::EffectFeeds> {
    Some(Arc::new(move || feeds(&reader)))
}

fn offline_saturation(making: Making) -> Result<Made, Unmade> {
    made!(saturation_engine::Saturation::offline(making.rate, making.max_frames), latency)
}

/// Live pitch correction: it also takes the song's chords.
fn pitch_correction_made(making: Making) -> Made {
    let (controller, processor) = pitch_correction_engine::PitchCorrection::new(making.rate);
    let controller = Arc::new(controller);
    let (kept, chords, heard) = (Arc::clone(&controller), Arc::clone(&controller), controller.heard());
    let most_latency = controller.most_latency();
    Made {
        compressor_meters: None,
        feeds: Some(Arc::new(move || heard.feeds())),
        processor: Box::new(processor),
        parameters: Box::new(move |values: &Values| {
            controller.set_all(slot_values(values));
            Some(controller.latency())
        }),
        most_latency,
        collect: Box::new(move || {
            kept.collect();
        }),
        chords: Some(Box::new(move |spans| chords.set_chords(spans))),
        state: None,
        strike: None,
        instance: None,
    }
}

/// A kit, or a keyboard, of layered sounds: the instrument in the block's
/// state, followed as it is edited.
fn layers(
    block: &signal::Block,
    making: Making,
    loading: Option<TellLoading>,
    placement: Option<&Arc<effect_making::SamplerPlacement>>,
) -> Result<Made, sound_layers_engine::FileError> {
    let setup = sound_layers_engine::Setup {
        rate: making.rate.hz(),
        max_frames: making.max_frames,
        find: sound_layers_engine::on_this_computer(),
    };
    let tell = move |troubles: &[sound_layers_engine::Trouble]| {
        for trouble in troubles {
            tracing::warn!(layer = trouble.layer.0, why = %trouble.why, "layers: a layer doesn't sound as it should");
            if let Some(tell) = &loading {
                tell(Path::new(trouble.why.pack()), Loading::Failed(trouble.why.to_string()));
            }
        }
    };
    let offline = making.rendering == effect_making::Rendering::Offline;
    let (follower, mut processor) = sound_layers_engine::Follower::new(setup, block.state.as_deref(), offline, Box::new(tell))?;
    processor.follow_partition(placement.map(|placement| placement.ahead.clone()));
    let follower = Arc::new(follower);
    let (takes, frees, struck) = (Arc::clone(&follower), Arc::clone(&follower), Arc::clone(&follower));
    Ok(Made {
        compressor_meters: None,
        feeds: None,
        processor: Box::new(processor),
        most_latency: follower.most_latency(),
        parameters: Box::new(move |_: &Values| Some(follower.latency())),
        collect: Box::new(move || frees.collect()),
        chords: None,
        state: Some(Box::new(move |state| takes.take(state))),
        strike: Some(Box::new(move |key, velocity, sent| struck.strike(key, velocity, sent))),
        instance: None,
    })
}

fn built_in(
    name: &str,
    block: &signal::Block,
    making: Making,
    loading: Option<&TellLoading>,
    placement: Option<&std::sync::Arc<effect_making::SamplerPlacement>>,
) -> Result<Made, Unmade> {
    let failed = |why: String| Unmade::Failed {
        id: block.kind.processor().to_string(),
        why,
    };
    if let Some(effect) = note_effects::NoteEffect::named(name) {
        made!(note_effects_engine::NoteEffects::new(effect, making.rate));
    }
    match name {
        "reverb" => made!(
            reverb_engine::Reverb::new(making.rate, making.max_frames),
            collect,
            |controller: &Arc<reverb_engine::ReverbController>| {
                let controller = Arc::clone(controller);
                let last = std::sync::Mutex::new(std::time::Instant::now());
                Some(Arc::new(move || {
                    let now = std::time::Instant::now();
                    let before = std::mem::replace(&mut *last.lock().unwrap_or_else(std::sync::PoisonError::into_inner), now);
                    controller.feeds(now.saturating_duration_since(before).as_secs_f64())
                }) as effect_making::EffectFeeds)
            }
        ),
        "delay" => made!(
            delay_engine::Delay::new(making.rate, making.max_frames),
            collect,
            |controller: &Arc<delay_engine::DelayController>| {
                let controller = Arc::clone(controller);
                Some(Arc::new(move || controller.feeds()) as effect_making::EffectFeeds)
            }
        ),
        "eq" => {
            let (controller, processor) = eq_engine::Eq::from_slot(&block.params, making.rate, making.max_frames);
            let label = if block.name.is_empty() {
                format!("EQ {}", block.id)
            } else {
                block.name.clone()
            };
            controller.analyzer().set_label(&label);
            let reader = controller.reader();
            made!((controller, processor.with_sidechain().with_midi()), latency, |_| None, |_| {
                Some(Arc::new(move || reader.read().feeds()) as effect_making::EffectFeeds)
            })
        }
        "comp" => made!(
            comp_engine::Comp::new(making.rate, making.max_frames),
            latency,
            |controller: &comp_engine::CompController| {
                let meters = controller.meters();
                Some(Box::new(move || meters.readings()) as effect_making::CompressorMeters)
            },
            |controller: &comp_engine::CompController| {
                let reader = controller.reader();
                Some(Arc::new(move || reader.read().feeds()) as effect_making::EffectFeeds)
            }
        ),
        "de-esser" => made!(
            deesser_engine::Deesser::new(making.rate),
            latency,
            |controller: &deesser_engine::DeesserController| {
                let meters = controller.meters();
                Some(Box::new(move || meters.readings()) as effect_making::CompressorMeters)
            },
            |controller: &deesser_engine::DeesserController| read_by_panel(controller.reader(), deesser_engine::Reader::feeds)
        ),
        "gate" => made!(
            gate_engine::Gate::new(making.rate),
            latency,
            |_| None,
            |controller: &gate_engine::GateController| read_by_panel(controller.reader(), |reader| reader.feeds())
        ),
        "bass-channel" => {
            let files = bass_channel_engine::paths(block.state.as_deref()).map_err(failed)?;
            let load = |path: &Option<String>| {
                path.as_ref()
                    .map(|p| std::fs::read(p).map_err(|e| failed(format!("{p}: {e}"))))
                    .transpose()
            };
            let (a, b) = (load(&files[0])?, load(&files[1])?);
            made!(
                bass_channel_engine::BassChannel::with_state(making.rate, [a.as_deref(), b.as_deref()], block.state.as_deref())
                    .map_err(failed)?,
                latency,
                |_| None,
                |controller: &bass_channel_engine::BassChannelController| {
                    let meters = controller.reader();
                    Some(Arc::new(move || meters.feeds()) as effect_making::EffectFeeds)
                }
            )
        }
        "limiter" => made!(
            limiter_engine::Limiter::new(making.rate, making.max_frames),
            latency,
            |_| None,
            |controller: &limiter_engine::LimiterController| read_by_panel(controller.reader(), limiter_engine::Reader::feeds)
        ),
        "master-limiter" => {
            let (controller, processor) = limiter_engine::MasterLimiter::new(making.rate, making.max_frames);
            let feeds = read_by_panel(controller.reader(), limiter_engine::Reader::feeds);
            made!((controller, processor), fed_by feeds)
        }
        "saturation" => made!(
            saturation_engine::Saturation::insert(making.rate, making.max_frames, &block.id),
            latency,
            |_| None,
            |controller: &saturation_engine::SaturationController| {
                let reader = controller.reader();
                Some(Arc::new(move || reader.read().feeds()) as effect_making::EffectFeeds)
            }
        ),
        "modulation" => made!(
            modulation_engine::Modulation::new(making.rate, making.max_frames),
            collect,
            |controller: &Arc<modulation_engine::ModulationController>| {
                let reader = modulation_engine::Reader::new(controller);
                Some(Arc::new(move || reader.read().feeds()) as effect_making::EffectFeeds)
            }
        ),
        "pitch" => {
            let (controller, processor) = pitch_engine::Pitch::new(making.rate, making.max_frames);
            let feeds = read_by_panel(controller.reader(), |reader| reader.feeds());
            made!((controller, processor), latency_collect, fed_by feeds)
        }
        "unison" => made!(
            unison_engine::Unison::new(making.rate, making.max_frames),
            latency,
            |_| None,
            |controller: &unison_engine::UnisonController| read_by_panel(controller.reader(), |reader| reader.feeds())
        ),
        "pitch-correction" => Ok(pitch_correction_made(making)),
        "transient" => {
            let (controller, processor) = transient_engine::Transient::new(making.rate);
            let feeds = read_by_panel(controller.reader(), |reader| reader.feeds());
            made!((controller, processor), fed_by feeds)
        }
        "bass-enhancer" => made!(
            bass_enhancer_engine::BassEnhancer::new(making.rate),
            latency,
            |_| None,
            |controller: &bass_enhancer_engine::BassEnhancerController| {
                let read = controller.reader();
                Some(Arc::new(read) as effect_making::EffectFeeds)
            }
        ),
        "mic-modeling" => {
            // The models are private files, installed where old Studio put them.
            let env = std::env::var_os;
            let folder = mic_modeling_engine::models_folder(env("FTS_MIC_MODELS"), env("XDG_DATA_HOME"), env("HOME"));
            let pair = mic_modeling_engine::Mic::insert(making.rate, mic_modeling_engine::installed(folder), &block.id)
                .map_err(|why| failed(why.to_string()))?;
            made!(pair, collect)
        }
        "drum-trigger" => {
            let (controller, processor) = drum_trigger_engine::Trigger::new(making.rate, making.max_frames);
            let feeds = read_by_panel(controller.reader(), drum_trigger_engine::Reader::feeds);
            made!((controller, processor), latency_collect, fed_by feeds)
        }
        "nam" => {
            let (controller, processor) = nam_engine::NeuralAmp::new(making.rate, making.max_frames);
            // None chosen yet: its sound goes through it.
            if let Some(capture) = block.state.as_deref().filter(|path| !path.is_empty()) {
                controller.load(Path::new(capture)).map_err(|why| failed(why.to_string()))?;
            }
            let feeds = read_by_panel(controller.reader(), |reader| reader.feeds());
            made!((controller, processor), latency_collect, fed_by feeds)
        }
        "amp-sim" => {
            let (controller, processor) = amp_sim_engine::AmpSim::new(making.rate, making.max_frames);
            if let Some(text) = block.state.as_deref() {
                let rig: amp_sim::Rig = serde_json::from_str(text).map_err(|why| failed(why.to_string()))?;
                // No amp chosen yet: its sound goes through it.
                if !rig.amp.is_empty() {
                    controller.load(&rig).map_err(|why| failed(why.to_string()))?;
                }
            }
            let feeds = read_by_panel(controller.reader(), |reader| reader.feeds());
            made!((controller, processor), latency_collect, fed_by feeds)
        }
        "synth" => {
            let (controller, processor) = synth_engine::Synth::new(making.max_frames, making.rate.hz() as f32);
            let oscillator = synth_dsp::NativeOscillator::new(making.rate.hz());
            controller
                .play(Box::new(oscillator))
                .map_err(|_| failed("its generator wasn't taken".into()))?;
            made!((controller, processor), collect)
        }
        // No folder: old Studio's synthesized kit, what its references played.
        "guide" => {
            let kit = match block.state.as_deref() {
                Some(folder) => guide_instrument::Kit::from_folder(Path::new(folder), making.rate.hz()),
                None => guide_instrument::Kit::synthesized(making.rate.hz()),
            };
            let instrument = guide_instrument::GuideInstrument::new(kit);
            let hand = instrument.hand();
            Ok(Made {
                compressor_meters: None,
                feeds: None,
                processor: Box::new(instrument),
                parameters: Box::new(|_: &Values| None),
                most_latency: 0,
                collect: Box::new(|| {}),
                chords: None,
                state: None,
                strike: Some(Box::new(move |key, _, sent| {
                    hand.strike(key);
                    sent();
                })),
                instance: None,
            })
        }
        "sampler" => {
            let spec = block
                .state
                .as_deref()
                .ok_or_else(|| failed("its state names no instrument".into()))?;
            let spec = sampler_source(Path::new(spec)).map_err(failed)?;
            let (controller, mut processor) = sampler_engine::Sampler::new(making.max_frames);
            processor.follow_partition(placement.map(|p| p.ahead.clone()));
            processor.set_offline(making.rendering == effect_making::Rendering::Offline);
            let controller = std::sync::Arc::new(controller);
            let rate = making.rate.hz();
            let loading = loading.cloned();
            let another_told = loading.clone();
            let tell = move |spec: &Path, how: Loading| {
                if let Some(tell) = &loading {
                    tell(spec, how);
                }
            };
            if spec.extension().is_some_and(|kind| kind == "signalpack") && making.rendering == effect_making::Rendering::Live {
                if !spec.is_file() {
                    return Err(failed(format!("there's no instrument at {}", spec.display())));
                }
                // A pack is large: decoded beside the engine, silent until
                // it's in, so the song plays and the window answers meanwhile.
                let into = std::sync::Arc::clone(&controller);
                let placement = placement.cloned();
                tell(&spec, Loading::Started);
                std::thread::Builder::new()
                    .name("sampler-pack".into())
                    .spawn(move || {
                        let taken = |bank| into.play(bank).map_err(|_| "its bank wasn't taken".to_owned());
                        let bank = instrument(&spec, rate, placement.as_ref().is_none_or(|p| p.live()));
                        let follow = bank.as_ref().ok().and_then(|bank| follow_input(bank, placement.as_ref()));
                        drop(placement);
                        match bank.and_then(taken) {
                            Ok(()) => {
                                tracing::info!(sampler.instrument = %spec.display(), "sampler: the instrument is in");
                                tell(&spec, Loading::Done);
                                drop(into);
                                drop(tell);
                                if let Some(follow) = follow {
                                    follow();
                                }
                            }
                            Err(why) => {
                                tracing::warn!(sampler.instrument = %spec.display(), %why, "sampler: the instrument didn't load");
                                tell(&spec, Loading::Failed(why));
                            }
                        }
                    })
                    .map_err(|why| failed(why.to_string()))?;
            } else {
                let live = making.rendering == effect_making::Rendering::Live;
                let bank = instrument(&spec, rate, live && placement.is_none_or(|p| p.live())).map_err(failed)?;
                if live
                    && spec.extension().is_some_and(|kind| kind == "signalpreset")
                    && let Some(follow) = follow_input(&bank, placement)
                {
                    std::thread::Builder::new()
                        .name("sampler-heads".into())
                        .spawn(follow)
                        .map_err(|why| failed(why.to_string()))?;
                }
                controller.play(bank).map_err(|_| failed("its bank wasn't taken".into()))?;
            }
            let another = (making.rendering == effect_making::Rendering::Live)
                .then(|| super::sampler::another(&controller, rate, placement.cloned(), another_told));
            let kept = std::sync::Arc::clone(&controller);
            Ok(Made {
                compressor_meters: None,
                feeds: None,
                most_latency: processor::Processor::latency(&processor),
                processor: Box::new(processor),
                parameters: Box::new(move |values: &Values| {
                    controller.set_all(slot_values(values));
                    controller.collect();
                    None
                }),
                collect: Box::new(move || {
                    kept.collect();
                }),
                chords: None,
                state: another,
                strike: None,
                instance: None,
            })
        }
        "layers" => layers(block, making, loading.cloned(), placement).map_err(|why| failed(why.to_string())),
        other => Err(Unmade::NoSuchBuiltIn {
            id: format!("fts:{other}"),
        }),
    }
}

/// The instrument at `spec`, decoded, for every channel: a `.signalpack`, or
/// a library's own description beside its samples.
fn sampler_source(path: &Path) -> Result<std::path::PathBuf, String> {
    if path.extension().is_none_or(|ext| ext != "signalengine") {
        return Ok(path.to_owned());
    }
    let engine = sampler_bank::EngineSpec::from_file(path).map_err(|why| why.to_string())?;
    if !matches!(engine.layers.as_slice(),[l] if l.mic=="default" && !l.bypass && l.gain_db==0. && l.pan==0. && l.fx_chain.is_empty())
        || !engine.block.overrides.is_empty()
    {
        return Err("This sampler needs a single unprocessed engine layer".into());
    }
    Ok(path.parent().unwrap_or(Path::new("")).join(engine.block.pack))
}

// A pack may finish opening after the user changes the arm switch.
// Subscribe first, reconcile once, then do nothing until the next change.
// The worker holds no reference to the controller or the slot.
pub(crate) fn follow_input(
    bank: &sampler_bank::SamplerBank,
    placement: Option<&std::sync::Arc<effect_making::SamplerPlacement>>,
) -> Option<impl FnOnce() + Send + 'static + use<>> {
    let placement = placement?;
    let changes = placement.subscribe();
    let weak = std::sync::Arc::downgrade(placement);
    let caches = bank.sample_caches("slot");
    Some(move || {
        while let Some(live) = weak.upgrade().map(|p| p.live()) {
            for cache in &caches {
                cache.set_live(live);
            }
            if changes.recv().is_err() {
                break;
            }
        }
    })
}

pub(crate) fn instrument(spec: &Path, rate: u32, live: bool) -> Result<sampler_bank::SamplerBank, String> {
    const SLOT: &str = "slot";
    let mut bank = sampler_bank::SamplerBank::new(rate);
    if spec.extension().is_some_and(|kind| kind == "signalpack") {
        bank.open_pack(SLOT, spec).map_err(|why| why.to_string())?;
        bank.set_default_instrument(SLOT);
    } else {
        bank.load_instrument(SLOT, spec, spec.parent(), "", "")
            .map_err(|why| why.to_string())?;
    }
    for cache in bank.sample_caches(SLOT) {
        cache.set_live(live);
    }
    let read = bank.preload_instrument(SLOT).map_err(|why| why.to_string())?;
    // Loaded with none of its sounds, it would be a silent instrument.
    if read.failed > 0 && read.loaded + read.skipped == 0 {
        return Err(format!("none of its {} samples read: are they where they were?", read.failed));
    }
    if read.failed > 0 {
        tracing::warn!(library = %spec.display(), failed = read.failed, loaded = read.loaded, "some of the library's samples don't read");
    }
    Ok(bank)
}

#[cfg(test)]
mod tests {
    /// A library whose samples aren't there says so.
    #[test]
    fn a_library_without_its_samples_isnt_loaded() {
        let home = tempfile::tempdir().expect("a folder");
        let spec = home.path().join("gone.styx");
        let text = "name \"gone\"\nzones ({file \"gone.wav\", key_min 0, key_max 127, root_key 60, vel_min 0, vel_max 127})\n";
        std::fs::write(&spec, text).expect("written");
        let why = super::instrument(&spec, 48_000, true).err().expect("refused");
        assert!(why.contains("samples read"), "{why}");
    }

    #[test]
    fn the_scan_is_remembered_in_the_platforms_cache_folder() {
        use super::{PathBuf, scan_cache_in};
        let home = || Some(PathBuf::from("/home/someone"));
        let file = format!("FastTrackStudio/plugin-scan-{}.json", plugin_scan::CACHE_REVISION);
        assert_eq!(
            scan_cache_in(true, None, home()),
            Some(PathBuf::from("/home/someone/Library/Caches").join(&file))
        );
        assert_eq!(
            scan_cache_in(false, None, home()),
            Some(PathBuf::from("/home/someone/.cache").join(&file))
        );
        assert_eq!(
            scan_cache_in(false, Some(PathBuf::from("/cache")), home()),
            Some(PathBuf::from("/cache").join(&file))
        );
        assert_eq!(scan_cache_in(false, None, None), None);
    }
}

#[test]
fn a_single_engine_resolves_its_pack() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("Kick.signalengine");
    let engine = r#"name "Kick"
description ""
engine_type "kick"
block {pack "Kick.signalpack", overrides ()}
layers ({id "main", mic "default", gain_db 0.0, pan 0.0, bypass false, fx_chain ()})
"#;
    std::fs::write(&file, engine).unwrap();
    assert_eq!(sampler_source(&file).unwrap(), dir.path().join("Kick.signalpack"));
    std::fs::write(&file, engine.replace("false", "true")).unwrap();
    assert!(sampler_source(&file).is_err());
}
