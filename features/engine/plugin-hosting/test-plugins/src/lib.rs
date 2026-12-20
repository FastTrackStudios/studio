//! CLAP plug-ins built in this workspace, so every plug-in hosting test
//! runs with no third-party plug-in installed, and the build step tests call
//! to make them ([`bundles`]).
//!
//! - **Gain Delay** ([`GAIN_DELAY`]): a stereo effect. Its input, [`sound::DELAY`]
//!   frames late, times Gain (dB, -60 to 12, id 0), flipped by Invert
//!   (stepped, id 1). Latency and tail [`sound::DELAY`]. Showing its editor
//!   plays a gesture: Gain to -12 dB, sent out as the plug-in's own change.
//! - **Synth** ([`SYNTH`]): an instrument, one sine voice per note (Level
//!   0 to 1, id 0; Octave -2 to 2, stepped, id 1); CLAP note events or MIDI.
//! - **Crash** ([`CRASH`]): aborts the process when an instance is made. Its
//!   descriptor reads fine.
//! - **Latency** ([`LATENCY`]): a stereo effect playing its input as many
//!   frames late as Latency says (0 to 256, stepped, id 0, default 64). A
//!   new Latency asks the host to restart; the latency changes from the
//!   next activation, as CLAP has it, and is what it reports.
//! - **Timeline** ([`TIMELINE`]): a stereo effect that reads its track's
//!   timeline when it's activated (FastTrackStudio's `host-timeline/1`) and
//!   claims its playback; each block its left channel is the number of
//!   notes it read, its right the timeline's revision now (-1 on both
//!   with no such extension).
//! - **Sidechain** ([`SIDECHAIN`]): a stereo effect with a stereo
//!   sidechain input besides its main one; its output is its main input
//!   plus 10 times its sidechain.
//!
//! And one that isn't built here: **Signal** ([`signal`], `apps/signal/clap`),
//! with [`legato`], a synthetic legato patch whose transitions' starts and
//! arrivals can be read off the audio.
//!
//! Each declares its parameters and keeps them as its state; the two that
//! work have an editor that opens no window. Each is an example of this
//! package built as a `cdylib` (`plugins/`); [`bundles`] runs cargo for
//! them, once per process, and lays each out as the platform's `.clap` (a
//! bundle folder on macOS, the library renamed elsewhere).

pub mod legato;
pub mod sound;

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::OnceLock,
};

/// The gain-and-delay effect's CLAP id.
pub const GAIN_DELAY: &str = "com.fasttrackstudio.test.gain-delay";
/// The synth's CLAP id.
pub const SYNTH: &str = "com.fasttrackstudio.test.synth";
/// The crashing plug-in's CLAP id.
pub const CRASH: &str = "com.fasttrackstudio.test.crash";
/// The CLAP id of the effect whose latency changes across a restart.
pub const LATENCY: &str = "com.fasttrackstudio.test.latency";
/// The CLAP id of the effect that reads its track's timeline
/// (`host-timeline/1`) and claims its playback.
pub const TIMELINE: &str = "com.fasttrackstudio.test.timeline";
/// The CLAP id of the effect with a sidechain input.
pub const SIDECHAIN: &str = "com.fasttrackstudio.test.sidechain";

/// Where the built plug-ins are.
#[derive(Debug, Clone)]
pub struct Bundles {
    /// A folder holding the gain-and-delay effect and the synth.
    pub good: PathBuf,
    /// A folder holding only the effect whose latency changes.
    pub changing: PathBuf,
    /// A folder holding only the crashing plug-in.
    pub crashing: PathBuf,
    /// A folder holding only the timeline plug-in.
    pub reading: PathBuf,
    /// A folder holding only the sidechain plug-in.
    pub keyed: PathBuf,
    pub gain_delay: PathBuf,
    pub synth: PathBuf,
    pub crash: PathBuf,
    pub latency: PathBuf,
    pub timeline: PathBuf,
    pub sidechain: PathBuf,
}

/// The four plug-ins, built and laid out as `.clap`s. Built once per
/// process; a failed build panics with cargo's own words (this is a test's
/// setup).
pub fn bundles() -> &'static Bundles {
    // layout:allow(static) a test process builds the plug-ins once, whichever test asks first
    static BUILT: OnceLock<Bundles> = OnceLock::new();
    BUILT.get_or_init(|| build_bundles().unwrap_or_else(|why| panic!("building the test plug-ins: {why}")))
}

/// A binary of this workspace (`package`'s `binary`), built as the tests
/// are: what a test runs when it needs a helper another package owns (the
/// scanner, `clap-host`'s `clap-scan`). Panics with cargo's words if the
/// build fails.
pub fn binary(package: &str, binary: &str) -> PathBuf {
    let built = cargo_build(&["-p", package, "--bin", binary]).unwrap_or_else(|why| panic!("building {package}'s {binary}: {why}"));
    built
        .into_iter()
        .find(|artifact| artifact.kind == "bin" && artifact.name == binary)
        .map(|artifact| artifact.path)
        .unwrap_or_else(|| panic!("cargo built no binary {binary}"))
}

fn build_bundles() -> Result<Bundles, String> {
    let built = cargo_build(&["-p", env!("CARGO_PKG_NAME"), "--examples"])?;
    let library = |name: &str| {
        built
            .iter()
            .find(|artifact| artifact.name == name && artifact.kind == "cdylib")
            .map(|artifact| artifact.path.clone())
            .ok_or_else(|| format!("cargo built no library {name}"))
    };
    let gain_delay = library("fts_test_gain_delay")?;
    let synth = library("fts_test_synth")?;
    let crash = library("fts_test_crash")?;
    let latency = library("fts_test_latency")?;
    let timeline = library("fts_test_timeline")?;
    let sidechain = library("fts_test_sidechain")?;
    // Beside cargo's own output: `target/<profile>/test-plugins`.
    let root = gain_delay
        .parent()
        .and_then(Path::parent)
        .ok_or("the library has no folder")?
        .join("test-plugins");
    let good = root.join("good");
    let crashing = root.join("crashing");
    let changing = root.join("changing");
    let reading = root.join("reading");
    let keyed = root.join("keyed");
    // nextest runs each test in a process of its own: the bundles are laid
    // out by one process at a time (a lock beside them), or two tear each
    // other's folders down ("Directory not empty", "No such file").
    std::fs::create_dir_all(&root).map_err(|why| format!("making {}: {why}", root.display()))?;
    let lock = std::fs::File::create(root.join(".lock")).map_err(|why| format!("the bundles' lock: {why}"))?;
    lock.lock().map_err(|why| format!("taking the bundles' lock: {why}"))?;
    Ok(Bundles {
        gain_delay: lay_out(&gain_delay, &good, "FTS Test Gain Delay", GAIN_DELAY)?,
        synth: lay_out(&synth, &good, "FTS Test Synth", SYNTH)?,
        crash: lay_out(&crash, &crashing, "FTS Test Crash", CRASH)?,
        latency: lay_out(&latency, &changing, "FTS Test Latency", LATENCY)?,
        timeline: lay_out(&timeline, &reading, "FTS Test Timeline", TIMELINE)?,
        sidechain: lay_out(&sidechain, &keyed, "FTS Test Sidechain", SIDECHAIN)?,
        reading,
        keyed,
        good,
        crashing,
        changing,
    })
}

/// One artifact cargo said it made.
struct Artifact {
    name: String,
    kind: String,
    path: PathBuf,
}

/// `cargo build <arguments>` in this workspace, with the profile and
/// target folder the tests were built with, and what it made.
fn cargo_build(arguments: &[&str]) -> Result<Vec<Artifact>, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .args(["build", "--message-format=json-render-diagnostics"])
        .args(arguments)
        .output()
        .map_err(|why| format!("running cargo: {why}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).into_owned());
    }
    let mut made = Vec::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let Ok(message) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        if message["reason"] != "compiler-artifact" {
            continue;
        }
        let target = &message["target"];
        let name = target["name"].as_str().unwrap_or_default();
        // An example's kind is `example`; what it builds is in `crate_types`.
        let kinds: Vec<serde_json::Value> = ["kind", "crate_types"]
            .iter()
            .flat_map(|field| target[*field].as_array().cloned().unwrap_or_default())
            .collect();
        let files = message["filenames"].as_array().cloned().unwrap_or_default();
        let executable = message["executable"].as_str().map(PathBuf::from);
        for kind in kinds.iter().filter_map(|kind| kind.as_str()) {
            let path = match kind {
                "bin" => executable.clone(),
                "cdylib" => files
                    .iter()
                    .filter_map(|file| file.as_str())
                    .find(|file| [".dylib", ".so", ".dll"].iter().any(|end| file.ends_with(end)))
                    .map(PathBuf::from),
                _ => None,
            };
            if let Some(path) = path {
                made.push(Artifact {
                    name: name.to_string(),
                    kind: kind.to_string(),
                    path,
                });
            }
        }
    }
    Ok(made)
}

/// `library` as `<folder>/<name>.clap`, replaced whole (a renamed copy, so a
/// process that has the old one loaded keeps it).
fn lay_out(library: &Path, folder: &Path, name: &str, id: &str) -> Result<PathBuf, String> {
    let fail = |why: std::io::Error| format!("laying out {name}: {why}");
    std::fs::create_dir_all(folder).map_err(fail)?;
    let bundle = folder.join(format!("{name}.clap"));
    // Staged and set aside under names that aren't bundles (no `.clap`), so
    // a scan never finds them; any a killed process left are cleared here,
    // under the lock (earlier ones were bundles a scan took for this one).
    if let Ok(entries) = std::fs::read_dir(folder) {
        for entry in entries.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            if file.starts_with(&format!(".{name}.")) {
                let _ = std::fs::remove_dir_all(entry.path()).or_else(|_| std::fs::remove_file(entry.path()));
            }
        }
    }
    // Already laid out from this very library: left alone, so a test in
    // another process loading it never finds it half replaced.
    let laid = if cfg!(target_os = "macos") { bundle.join("Contents").join("MacOS").join(name) } else { bundle.clone() };
    let same = |a: &Path, b: &Path| matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b);
    let plist_same = !cfg!(target_os = "macos") || std::fs::read_to_string(bundle.join("Contents").join("Info.plist")).is_ok_and(|text| text == info_plist(name, id));
    if same(library, &laid) && plist_same {
        return Ok(bundle);
    }
    let staging = folder.join(format!(".{name}.{}.staging", std::process::id()));
    if cfg!(target_os = "macos") {
        let executable = staging.join("Contents").join("MacOS");
        std::fs::create_dir_all(&executable).map_err(fail)?;
        std::fs::copy(library, executable.join(name)).map_err(fail)?;
        std::fs::write(staging.join("Contents").join("Info.plist"), info_plist(name, id)).map_err(fail)?;
        if bundle.exists() {
            // A folder can't be renamed over: move the old one aside first.
            let old = folder.join(format!(".{name}.{}.old", std::process::id()));
            std::fs::rename(&bundle, &old).map_err(fail)?;
            let _ = std::fs::remove_dir_all(&old);
        }
    } else {
        std::fs::copy(library, &staging).map_err(fail)?;
    }
    std::fs::rename(&staging, &bundle).map_err(fail)?;
    Ok(bundle)
}

fn info_plist(name: &str, id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>{name}</string>
  <key>CFBundleIdentifier</key><string>{id}</string>
  <key>CFBundleName</key><string>{name}</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleVersion</key><string>1.0.0</string>
</dict>
</plist>
"#
    )
}

/// Signal's CLAP id (`apps/signal/clap`).
pub const SIGNAL: &str = "com.fasttrackstudio.signal";

/// Signal as a CLAP, built from `apps/signal/clap` and laid out as
/// `Signal.clap` in a folder of its own (returned). Built once per
/// process; a failed build panics with cargo's words.
pub fn signal() -> &'static Path {
    // layout:allow(static) a test process builds the plug-in once, whichever test asks first
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| build_signal().unwrap_or_else(|why| panic!("building Signal's CLAP: {why}")))
}

fn build_signal() -> Result<PathBuf, String> {
    let built = cargo_build(&["-p", "signal-clap", "--lib"])?;
    let library = built
        .iter()
        .find(|artifact| artifact.name == "signal_clap" && artifact.kind == "cdylib")
        .map(|artifact| artifact.path.clone())
        .ok_or("cargo built no library signal_clap")?;
    let folder = library.parent().ok_or("the library has no folder")?.join("test-plugins").join("signal");
    std::fs::create_dir_all(&folder).map_err(|why| format!("making {}: {why}", folder.display()))?;
    let lock = std::fs::File::create(folder.join(".lock")).map_err(|why| format!("the bundle's lock: {why}"))?;
    lock.lock().map_err(|why| format!("taking the bundle's lock: {why}"))?;
    lay_out(&library, &folder, "Signal", SIGNAL)?;
    Ok(folder)
}

/// Signal's saved state naming `patch`: what a project keeps for it, as
/// nice-plug's CLAP state is framed (the JSON's length, 8 bytes little
/// endian, then the JSON: its persisted fields, each JSON itself).
#[must_use]
pub fn signal_state(patch: &Path) -> Vec<u8> {
    signal_state_live(patch, None)
}

/// [`signal_state`] with the instance's saved live setting (`live-version`,
/// in Signal's words: `"on transition 90"`, `"off"`), or none for the
/// default.
#[must_use]
pub fn signal_state_live(patch: &Path, live: Option<&str>) -> Vec<u8> {
    let field = serde_json::to_string(&patch.display().to_string()).expect("a path is a string");
    let mut fields = serde_json::json!({ "patch": field });
    if let Some(live) = live {
        fields["live-version"] = serde_json::Value::String(serde_json::to_string(live).expect("a word is a string"));
    }
    let json = serde_json::to_vec(&serde_json::json!({ "version": "", "params": {}, "fields": fields })).expect("plain data");
    let mut state = (json.len() as u64).to_le_bytes().to_vec();
    state.extend(json);
    state
}

/// The VST3 gain-and-delay's class id, as the VST3 host writes it after
/// `vst3:`: its 16 bytes in hex, in the order its four words are written.
pub const VST3_GAIN_DELAY: &str = "46545356334741494E44454C41590001";

/// Where the VST3 test plug-in is.
#[derive(Debug, Clone)]
pub struct Vst3Bundles {
    /// A folder holding only it.
    pub folder: PathBuf,
    /// Its `.vst3` bundle.
    pub gain_delay: PathBuf,
}

/// The VST3 gain-and-delay, built and laid out as the platform's `.vst3`
/// bundle (VST3's module layout: `Contents/<arch>-linux/<name>.so`,
/// `Contents/MacOS/<name>`, `Contents/x86_64-win/<name>.vst3`). Built once
/// per process; a failed build panics with cargo's own words.
pub fn vst3() -> &'static Vst3Bundles {
    // layout:allow(static) a test process builds the plug-in once, whichever test asks first
    static BUILT: OnceLock<Vst3Bundles> = OnceLock::new();
    BUILT.get_or_init(|| build_vst3().unwrap_or_else(|why| panic!("building the VST3 test plug-in: {why}")))
}

fn build_vst3() -> Result<Vst3Bundles, String> {
    let built = cargo_build(&["-p", env!("CARGO_PKG_NAME"), "--example", "fts_test_vst3_gain_delay"])?;
    let library = built
        .iter()
        .find(|artifact| artifact.name == "fts_test_vst3_gain_delay" && artifact.kind == "cdylib")
        .map(|artifact| artifact.path.clone())
        .ok_or("cargo built no VST3 library")?;
    let folder = library
        .parent()
        .and_then(Path::parent)
        .ok_or("the library has no folder")?
        .join("test-plugins")
        .join("vst3");
    std::fs::create_dir_all(&folder).map_err(|why| format!("making {}: {why}", folder.display()))?;
    let lock = std::fs::File::create(folder.join(".lock")).map_err(|why| format!("the bundle's lock: {why}"))?;
    lock.lock().map_err(|why| format!("taking the bundle's lock: {why}"))?;
    let gain_delay = lay_out_vst3(&library, &folder, "FTS Test VST3 Gain Delay")?;
    Ok(Vst3Bundles { folder, gain_delay })
}

/// Where a VST3 bundle keeps its library, inside `Contents`.
fn vst3_binary(name: &str) -> PathBuf {
    if cfg!(target_os = "macos") {
        PathBuf::from("MacOS").join(name)
    } else if cfg!(target_os = "windows") {
        PathBuf::from("x86_64-win").join(format!("{name}.vst3"))
    } else {
        PathBuf::from(format!("{}-linux", std::env::consts::ARCH)).join(format!("{name}.so"))
    }
}

/// `library` as `<folder>/<name>.vst3`, replaced only when it changed.
fn lay_out_vst3(library: &Path, folder: &Path, name: &str) -> Result<PathBuf, String> {
    let fail = |why: std::io::Error| format!("laying out {name}: {why}");
    let bundle = folder.join(format!("{name}.vst3"));
    let inside = Path::new("Contents").join(vst3_binary(name));
    if std::fs::read(library).ok().is_some_and(|built| std::fs::read(bundle.join(&inside)).is_ok_and(|laid| laid == built)) {
        return Ok(bundle);
    }
    let staging = folder.join(format!(".{name}.{}.staging", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let binary = staging.join(&inside);
    std::fs::create_dir_all(binary.parent().ok_or("no folder")?).map_err(fail)?;
    std::fs::copy(library, &binary).map_err(fail)?;
    if cfg!(target_os = "macos") {
        std::fs::write(staging.join("Contents").join("Info.plist"), info_plist(name, "com.fasttrackstudio.test.vst3-gain-delay")).map_err(fail)?;
    }
    if bundle.exists() {
        let old = folder.join(format!(".{name}.{}.old", std::process::id()));
        std::fs::rename(&bundle, &old).map_err(fail)?;
        let _ = std::fs::remove_dir_all(&old);
    }
    std::fs::rename(&staging, &bundle).map_err(fail)?;
    Ok(bundle)
}

#[cfg(test)]
mod tests;
