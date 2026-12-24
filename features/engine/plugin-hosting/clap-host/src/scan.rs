//! Finding CLAP plug-ins, out of process.
//!
//! A scan looks through folders for `.clap` bundles ([`bundles_in`]) and
//! runs the helper (`clap-scan`) once per bundle to list what it holds,
//! without making an instance ([`helper::list`]: CLAP's factory gives id,
//! name, vendor, version and features without one), then once per plug-in
//! to read its ports, which needs an instance ([`helper::probe`]). The
//! helper prints JSON and exits. When it dies (a plug-in that crashes or
//! aborts as it loads or starts) or runs past [`TIME_LIMIT`], only the
//! helper is lost: the plug-in it was probing is reported with why, and
//! the scan carries on with the next.

use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc,
    time::Duration,
};

use plugin_host::{Descriptor, Format, PluginId};
use serde::{Deserialize, Serialize};

/// How long one helper may take before it's killed and its plug-in
/// reported as hanging.
pub const TIME_LIMIT: Duration = Duration::from_secs(30);

/// How many helpers run at once.
const AT_ONCE: usize = 8;

/// How deep into a folder bundles are looked for (vendors nest them).
const DEPTH: usize = 4;

/// One plug-in as a bundle's factory lists it, before any instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    pub features: Vec<String>,
}

/// Every `.clap` under `folders`, in order, each once. A missing folder is
/// skipped. On macOS a bundle is a folder; elsewhere a file.
pub fn bundles_in(folders: &[PathBuf]) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for folder in folders {
        walk(folder, DEPTH, &mut found);
    }
    found
}

fn walk(folder: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    entries.sort();
    for path in entries {
        if path.extension().is_some_and(|extension| extension.eq_ignore_ascii_case("clap")) {
            if !found.contains(&path) {
                found.push(path);
            }
        } else if depth > 0 && std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.is_dir()) {
            walk(&path, depth - 1, found);
        }
    }
}

/// What one helper run said.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ran<T> {
    Answered(T),
    /// It ran and said it couldn't (the bundle doesn't load, no such plug-in).
    Refused(String),
    /// It died or hung: the plug-in crashed it.
    Crashed(String),
}

/// The helper, at `program`.
#[derive(Debug, Clone)]
pub struct Helper {
    pub program: PathBuf,
}

impl Helper {
    /// What `bundle` holds.
    pub fn list(&self, bundle: &Path) -> Ran<Vec<Listed>> {
        self.run(&["list".as_ref(), bundle.as_os_str()])
    }

    /// `id`'s descriptor, read from an instance made in the helper.
    pub fn probe(&self, bundle: &Path, id: &str) -> Ran<Descriptor> {
        self.run(&["probe".as_ref(), bundle.as_os_str(), id.as_ref()])
    }

    fn run<T: serde::de::DeserializeOwned>(&self, arguments: &[&std::ffi::OsStr]) -> Ran<T> {
        let child = Command::new(&self.program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        let child = match child {
            Ok(child) => child,
            Err(why) => return Ran::Refused(format!("the scan's helper {} didn't start: {why}", self.program.display())),
        };
        let id = child.id();
        let (sent, came) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = sent.send(child.wait_with_output());
        });
        let output = match came.recv_timeout(TIME_LIMIT) {
            Ok(Ok(output)) => output,
            Ok(Err(why)) => return Ran::Crashed(format!("its helper was lost: {why}")),
            Err(_) => {
                kill(id);
                return Ran::Crashed(format!("it hung for {} s", TIME_LIMIT.as_secs()));
            }
        };
        if !output.status.success() {
            let said = String::from_utf8_lossy(&output.stderr).trim().to_string();
            return match output.status.code() {
                Some(REFUSED) => Ran::Refused(said),
                _ => Ran::Crashed(died(output.status, &said)),
            };
        }
        match serde_json::from_slice(&output.stdout) {
            Ok(answer) => Ran::Answered(answer),
            Err(why) => Ran::Crashed(format!("its helper printed something unreadable: {why}")),
        }
    }
}

/// The helper's exit code when it ran and refused (as opposed to dying).
pub const REFUSED: i32 = 3;

fn died(status: std::process::ExitStatus, said: &str) -> String {
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(signal) = status.signal() {
            let name = match signal {
                6 => " (abort)",
                11 => " (segmentation fault)",
                10 => " (bus error)",
                4 => " (illegal instruction)",
                _ => "",
            };
            return format!("it crashed the scan: signal {signal}{name}");
        }
    }
    match said {
        "" => format!("it crashed the scan: {status}"),
        said => format!("it crashed the scan: {status}: {said}"),
    }
}

fn kill(process: u32) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill").args(["-9", &process.to_string()]).status();
    }
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill").args(["/F", "/PID", &process.to_string()]).status();
    }
}

/// What scanning one bundle found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub descriptors: Vec<Descriptor>,
    /// A plug-in (or, with no id, the whole bundle) that didn't read, and why.
    pub failed: Vec<(Option<PluginId>, String)>,
    /// A plug-in that crashed or hung its helper.
    pub crashed: Vec<(PluginId, String)>,
    /// A plug-in left alone because it's blocked.
    pub skipped: Vec<PluginId>,
}

/// Scan `bundles` with `helper`, several at once, skipping the ids
/// `blocked` says. Each bundle's findings, in the order given.
pub fn scan(helper: &Helper, bundles: &[PathBuf], blocked: &(dyn Fn(&PluginId) -> bool + Sync)) -> Vec<(PathBuf, Found)> {
    let mut results = Vec::with_capacity(bundles.len());
    for chunk in bundles.chunks(AT_ONCE) {
        let found: Vec<Found> = std::thread::scope(|scope| {
            let running: Vec<_> = chunk
                .iter()
                .map(|bundle| scope.spawn(move || scan_bundle(helper, bundle, blocked)))
                .collect();
            running.into_iter().map(|run| run.join().unwrap_or_default()).collect()
        });
        results.extend(chunk.iter().cloned().zip(found));
    }
    results
}

fn scan_bundle(helper: &Helper, bundle: &Path, blocked: &(dyn Fn(&PluginId) -> bool + Sync)) -> Found {
    let mut found = Found::default();
    let listed = match helper.list(bundle) {
        Ran::Answered(listed) => listed,
        Ran::Refused(why) | Ran::Crashed(why) => {
            found.failed.push((None, why));
            return found;
        }
    };
    for plugin in listed {
        let id = PluginId::new(Format::Clap, plugin.id.clone());
        if blocked(&id) {
            found.skipped.push(id);
            continue;
        }
        match helper.probe(bundle, &plugin.id) {
            Ran::Answered(descriptor) => found.descriptors.push(descriptor),
            Ran::Refused(why) => found.failed.push((Some(id), why)),
            Ran::Crashed(why) => found.crashed.push((id, why)),
        }
    }
    found
}

/// The helper's own work, in its process: load a bundle and answer. Every
/// function here may be killed by the plug-in it touches.
pub mod helper {
    use std::{ffi::CString, path::Path, sync::Arc};

    use clack_extensions::{
        audio_ports::{AudioPortFlags, AudioPortInfoBuffer, PluginAudioPorts},
        note_ports::{NotePortInfoBuffer, PluginNotePorts},
    };
    use clack_host::prelude::*;
    use plugin_host::{AudioPort, Descriptor, Format, PluginId, Ports};

    use super::Listed;
    use crate::handlers::{Host, Main, Notices, Shared};

    fn entry(bundle: &Path) -> Result<PluginEntry, String> {
        // SAFETY: loading a plug-in runs its code; this process exists to
        // be the one that dies if it misbehaves.
        unsafe { PluginEntry::load(bundle) }.map_err(|why| format!("it doesn't load as a CLAP: {why}"))
    }

    /// What `bundle`'s factory lists. No instance is made.
    pub fn list(bundle: &Path) -> Result<Vec<Listed>, String> {
        let entry = entry(bundle)?;
        let factory = entry.get_plugin_factory().ok_or("it has no plug-in factory")?;
        let text = |text: Option<&std::ffi::CStr>| text.map(|text| text.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(factory
            .plugin_descriptors()
            .filter_map(|descriptor| {
                Some(Listed {
                    id: descriptor.id()?.to_string_lossy().into_owned(),
                    name: text(descriptor.name()),
                    vendor: text(descriptor.vendor()),
                    version: text(descriptor.version()),
                    features: descriptor
                        .features()
                        .map(|feature| feature.to_string_lossy().into_owned())
                        .collect(),
                })
            })
            .collect())
    }

    /// `id` in `bundle`, described from an instance: its ports, and whether
    /// it's an instrument (its features say so, or it takes notes and no
    /// sound).
    pub fn probe(bundle: &Path, id: &str) -> Result<Descriptor, String> {
        let listed = list(bundle)?
            .into_iter()
            .find(|listed| listed.id == id)
            .ok_or_else(|| format!("it has no plug-in {id}"))?;
        let entry = entry(bundle)?;
        let info = HostInfo::new(
            "Studio",
            "FastTrackStudio",
            "https://fasttrackstudio.com",
            env!("CARGO_PKG_VERSION"),
        )
        .map_err(|why| why.to_string())?;
        let notices = Arc::new(Notices::default());
        let main = std::thread::current().id();
        let shared_notices = Arc::clone(&notices);
        let c_id = CString::new(id).map_err(|why| why.to_string())?;
        let mut instance = PluginInstance::<Host>::new(
            move |_| Shared {
                notices: shared_notices,
                main,
                fts: std::sync::Arc::new(crate::fts::Fts::new(None)),
            },
            move |_| Main::new(notices),
            &entry,
            &c_id,
            &info,
        )
        .map_err(|why| format!("it didn't start: {why}"))?;
        let ports = ports(&mut instance);
        let instrument = listed.features.iter().any(|feature| feature == "instrument")
            || (ports.midi_in && !ports.audio_in.iter().any(|port| port.main));
        Ok(Descriptor {
            id: PluginId::new(Format::Clap, id),
            name: listed.name,
            vendor: listed.vendor,
            version: listed.version,
            instrument,
            ports,
            path: Some(bundle.display().to_string()),
            // This host offers none of the FTS host extensions yet, so there
            // is nothing to record: a plug-in asking finds none, in the
            // engine or sandboxed alike.
            host_extensions: Vec::new(),
        })
    }

    /// An instance's ports: its audio ports, or one stereo pair each way if
    /// it doesn't say (CLAP's default); a note port in or out.
    pub(crate) fn ports(instance: &mut PluginInstance<Host>) -> Ports {
        let mut handle = instance.plugin_handle();
        let mut ports = Ports::default();
        match handle.get_extension::<PluginAudioPorts>() {
            Some(audio) => {
                let mut buffer = AudioPortInfoBuffer::new();
                for is_input in [true, false] {
                    for index in 0..audio.count(&mut handle, is_input) {
                        let Some(info) = audio.get(&mut handle, index, is_input, &mut buffer) else {
                            continue;
                        };
                        let port = AudioPort {
                            name: String::from_utf8_lossy(info.name).into_owned(),
                            channels: u16::try_from(info.channel_count).unwrap_or(u16::MAX),
                            main: info.flags.contains(AudioPortFlags::IS_MAIN),
                        };
                        if is_input {
                            ports.audio_in.push(port)
                        } else {
                            ports.audio_out.push(port)
                        }
                    }
                }
            }
            None => {
                let stereo = |name: &str| AudioPort {
                    name: name.into(),
                    channels: 2,
                    main: true,
                };
                ports.audio_in.push(stereo("in"));
                ports.audio_out.push(stereo("out"));
            }
        }
        if let Some(notes) = handle.get_extension::<PluginNotePorts>() {
            let mut buffer = NotePortInfoBuffer::new();
            ports.midi_in = notes.count(&mut handle, true) > 0 && notes.get(&mut handle, 0, true, &mut buffer).is_some();
            ports.midi_out = notes.count(&mut handle, false) > 0;
        }
        ports
    }
}
