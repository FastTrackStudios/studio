//! This device's settings ([`device_settings::DeviceSettingsStore`]) kept
//! in one file, `studio-config`'s `device_settings` (`device.styx` in the
//! config folder). Only an assembly depends on it.
//!
//! The file is Styx, a field per group, each written as a session writes
//! a value (`session_text::value_text`):
//!
//! ```text
//! version 1
//! key_bindings {active "Mine", profiles ({bindings (...), name "Mine"})}
//! transport {stop "return"}
//! render_ahead {depth_ms 200, on true}
//! output {buffer_size 0, output_device "Scarlett", sample_rate 48000}
//! ```
//!
//! A group left out is its default. A group that doesn't read is its
//! default too, and said ([`DeviceSettingsStore::trouble`]); so a person's
//! hand edit isn't lost, the file is copied aside (`device.styx.unread`)
//! before it's first written again. Every change is written whole or not
//! at all (a `.part` file, renamed), on top of the file as it is by then:
//! another app of this device, open beside this one, keeps its settings
//! in it too.

use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

use device_settings::{DeviceAction, DeviceSettings, DeviceSettingsStore};
use key_bindings::KeyError;
use styx_tree::{Payload, Value};

/// The file format this build writes and reads.
const VERSION: &str = "1";

/// This device's settings in one file (or only in memory).
pub struct SettingsFile {
    path: Option<PathBuf>,
    is_action: fn(&str) -> bool,
    held: Mutex<Held>,
}

struct Held {
    settings: DeviceSettings,
    trouble: Option<String>,
    /// The file on disk holds something that didn't read: copy it aside
    /// before writing over it.
    set_aside: bool,
    /// Done, and not in the file yet.
    waiting: Vec<DeviceAction>,
}

impl SettingsFile {
    /// The settings kept at `path` (read now, written at each change), or
    /// only in memory when `None`. A binding must run a name `is_action`
    /// knows.
    pub fn open(path: Option<&Path>, is_action: fn(&str) -> bool) -> SettingsFile {
        let (settings, trouble) = match path {
            Some(path) => read(path, &DeviceSettings::default()),
            None => (DeviceSettings::default(), None),
        };
        SettingsFile {
            path: path.map(Path::to_path_buf),
            is_action,
            held: Mutex::new(Held {
                set_aside: trouble.is_some(),
                waiting: Vec::new(),
                settings,
                trouble,
            }),
        }
    }

    /// Defaults, kept only while it runs.
    pub fn in_memory(is_action: fn(&str) -> bool) -> SettingsFile {
        SettingsFile::open(None, is_action)
    }

    /// Where the settings are kept, if anywhere.
    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }
}

/// Where a file that didn't read is copied before it's written over.
pub fn aside(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".unread");
    PathBuf::from(name)
}

/// [`aside`], or the first numbered one after it that nothing else is in.
fn free_aside(path: &Path, text: &[u8]) -> PathBuf {
    let first = aside(path);
    let numbered = (2..).map(|n| {
        let mut name = first.as_os_str().to_owned();
        name.push(format!("-{n}"));
        PathBuf::from(name)
    });
    let is_free = |at: &PathBuf| match fs::read(at) {
        Ok(there) => there == text,
        Err(why) => why.kind() == std::io::ErrorKind::NotFound,
    };
    std::iter::once(first.clone()).chain(numbered).find(is_free).unwrap_or(first)
}

/// Held while the file is read, changed and written, by one app at a time.
/// None: nothing can be locked there, and the change goes on without.
fn claim(path: &Path) -> Option<fs::File> {
    let mut name = path.as_os_str().to_owned();
    name.push(".lock");
    fs::create_dir_all(path.parent()?).ok()?;
    let file = fs::File::options()
        .create(true)
        .read(true)
        .append(true)
        .open(PathBuf::from(name))
        .ok()?;
    file.lock().ok()?;
    Some(file)
}

/// The settings as a file holds them.
pub fn text(settings: &DeviceSettings) -> String {
    let mut text = format!(
        "version {VERSION}\nkey_bindings {}\ntransport {}\nrender_ahead {}\noutput {}\nfollowing {}\nplugin_failure {}\ndisplay {}\nmidi {}\nopen_home {}\nplugin_folders {}\nrecovery {}\nediting {}\nexport_defaults {}\nrecording {}\neffect_looks {}\n",
        session_text::value_text(&settings.key_bindings),
        session_text::value_text(&settings.transport),
        session_text::value_text(&settings.render_ahead),
        session_text::value_text(&settings.output),
        session_text::value_text(&settings.following),
        session_text::value_text(&settings.plugin_failure),
        session_text::value_text(&settings.display),
        session_text::value_text(&settings.midi),
        session_text::value_text(&settings.open_home),
        session_text::value_text(&settings.plugin_folders),
        session_text::value_text(&settings.recovery),
        session_text::value_text(&settings.editing),
        session_text::value_text(&settings.export_defaults),
        session_text::value_text(&settings.recording),
        session_text::value_text(&settings.effect_looks),
    );
    // Left out with none: a build from before them reads the file whole.
    if settings.started {
        text.push_str("started true\n");
    }
    if !settings.macros.is_empty() {
        text.push_str("macros ");
        text.push_str(&session_text::value_text(&settings.macros));
        text.push('\n');
    }
    if !settings.read_macros.is_empty() {
        text.push_str("read_macros ");
        text.push_str(&session_text::value_text(&settings.read_macros));
        text.push('\n');
    }
    if !settings.export_presets.is_empty() {
        text.push_str("export_presets ");
        text.push_str(&session_text::value_text(&settings.export_presets));
        text.push('\n');
    }
    if settings.show_recording != Default::default() {
        text.push_str("show_recording ");
        text.push_str(&session_text::value_text(&settings.show_recording));
        text.push('\n');
    }
    if settings.standby != Default::default() {
        text.push_str("standby ");
        text.push_str(&session_text::value_text(&settings.standby));
        text.push('\n');
    }
    text
}

fn complete(text: &str) -> bool {
    [
        "key_bindings",
        "transport",
        "render_ahead",
        "output",
        "following",
        "plugin_failure",
        "display",
        "midi",
        "open_home",
        "plugin_folders",
    ]
    .iter()
    .all(|group| text.lines().any(|line| line.split_whitespace().next() == Some(group)))
}

/// An explicit import is all or nothing, unlike recovery at startup.
pub fn import(text: &str) -> Result<DeviceSettings, String> {
    let (settings, errors) = read_text(text, &DeviceSettings::default());
    if !complete(text) {
        return Err("Choose a complete device settings export".into());
    }
    if !errors.is_empty() {
        return Err(errors.join("; "));
    }
    settings.validate_defaults().map_err(str::to_owned)?;
    let guard = &settings.render_ahead;
    let output = &settings.output;
    if !(1..=render_ahead::MOST_MS).contains(&guard.depth_ms)
        || !(render_ahead::FEWEST_BLOCK..=render_ahead::MOST_BLOCK).contains(&guard.block_frames)
        || !(15..=120).contains(&settings.display.meter_hz)
        || settings.display.time_anchor > 2
        || settings.display.row_anchor > 2
        || (output.sample_rate != 0 && !(8000..=384000).contains(&output.sample_rate))
        || output.buffer_size > 65536
        || settings.plugin_folders.iter().any(|path| !Path::new(path).is_absolute())
    {
        return Err("Settings outside supported range".into());
    }
    Ok(settings)
}

fn backup(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    PathBuf::from(name)
}

/// The settings at `path`, and what didn't read: that is as `before` has it, all of it with no file.
fn read(path: &Path, before: &DeviceSettings) -> (DeviceSettings, Option<String>) {
    let recover = || {
        fs::read_to_string(backup(path))
            .ok()
            .and_then(|text| import(&text).ok())
            .unwrap_or_else(|| before.clone())
    };
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return (before.clone(), None),
        Err(why) => return (recover(), Some(format!("{}: {why}", path.display()))),
    };
    let (settings, mut unread) = read_text(&text, before);
    // An interrupted copy can end on a perfectly valid field boundary.
    // Older versions have fewer groups and no recovery copy.
    if unread.is_empty() && !complete(&text) && backup(path).exists() {
        unread.push("incomplete settings file".into());
    }
    if unread.is_empty() {
        return (settings, None);
    }
    // Repair only groups that did not read. Valid hand edits still win.
    let (settings, _) = read_text(&text, &recover());
    let trouble = (!unread.is_empty()).then(|| {
        format!(
            "{}: {}; using saved values or defaults, and the file is kept as {} when next written",
            path.display(),
            unread.join("; "),
            aside(path).display()
        )
    });
    (settings, trouble)
}

/// The settings a file's text holds on top of `before`, and each part that didn't read.
fn read_text(text: &str, before: &DeviceSettings) -> (DeviceSettings, Vec<String>) {
    let mut settings = before.clone();
    let root = match styx_tree::parse(text) {
        Ok(root) => root,
        Err(why) => return (settings, vec![format!("it isn't Styx: {why}")]),
    };
    let Some(Payload::Object(object)) = &root.payload else {
        return (settings, vec!["expected fields".into()]);
    };
    let mut unread = Vec::new();
    let mut seen_version = false;
    for entry in &object.entries {
        let Some(Payload::Scalar(key)) = &entry.key.payload else {
            unread.push("a field without a name".into());
            continue;
        };
        let value = &entry.value;
        let read = match key.text.as_str() {
            "version" => {
                seen_version = true;
                match &value.payload {
                    Some(Payload::Scalar(scalar)) if scalar.text == VERSION => Ok(()),
                    _ => return (before.clone(), vec![format!("this build reads version {VERSION}")]),
                }
            }
            "key_bindings" => group(value).map(|v| settings.key_bindings = v),
            "transport" => group(value).map(|v| settings.transport = v),
            "render_ahead" => group(value).map(|v| settings.render_ahead = v),
            "following" => group(value).map(|v| settings.following = v),
            "plugin_failure" => group(value).map(|v| settings.plugin_failure = v),
            "open_home" => group(value).map(|v| settings.open_home = v),
            "started" => group(value).map(|v| settings.started = v),
            "plugin_folders" => group(value).map(|v| settings.plugin_folders = v),
            "effect_looks" => group(value).map(|v| settings.effect_looks = v),
            "macros" => group(value).map(|v| settings.macros = v),
            "read_macros" => group(value).map(|v| settings.read_macros = v),
            "show_recording" => group(value).map(|v| settings.show_recording = v),
            "standby" => group(value).map(|v| settings.standby = v),
            "midi" => group(value).map(|v| settings.midi = v),
            "recording" => group(value).map(|v| {
                settings.recording = v;
                of_the_default_input(&mut settings.recording.inputs);
            }),
            "export_defaults" => group(value).map(|v| settings.export_defaults = v),
            "export_presets" => group(value).map(|v| settings.export_presets = v),
            "editing" => group(value).map(|v| settings.editing = v),
            "recovery" => group(value).map(|v| settings.recovery = v),
            "display" => group(value).map(|v| settings.display = v),
            "output" => group(value).map(|v| settings.output = v),
            other => Err(format!("no group is called `{other}`")),
        };
        if let Err(why) = read {
            unread.push(format!("`{}`: {why}", key.text));
        }
    }
    if !seen_version {
        unread.push("`version` is missing".into());
    }
    if let Err(reason) = settings.validate_defaults() {
        unread.push(reason.to_owned());
        settings.recording = before.recording.clone();
        settings.recovery = before.recovery.clone();
        settings.editing = before.editing.clone();
        settings.export_defaults = before.export_defaults.clone();
        settings.export_presets = before.export_presets.clone();
    }
    (settings, unread)
}

/// What a person called the default input's channels, on a PipeWire computer
/// that called the device `default_input` then: theirs still.
fn of_the_default_input(inputs: &mut std::collections::BTreeMap<String, String>) {
    let of = |channel: &str| {
        channel
            .strip_prefix("default_input ")
            .map(|n| format!("{} {n}", audio_device::SYSTEM_DEFAULT))
    };
    let before: Vec<String> = inputs.keys().filter(|channel| of(channel).is_some()).cloned().collect();
    for channel in before {
        if let (Some(now), Some(label)) = (of(&channel), inputs.remove(&channel)) {
            inputs.entry(now).or_insert(label);
        }
    }
}

fn group<T: serde::de::DeserializeOwned>(value: &Value) -> Result<T, String> {
    session_text::value_of(value)
}

impl SettingsFile {
    /// Write `settings` to the file, whole, copying aside first what
    /// didn't read.
    fn keep(&self, held: &mut Held, settings: &DeviceSettings) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir).map_err(|why| format!("{}: {why}", dir.display()))?;
        }
        if held.set_aside && path.exists() {
            let there = fs::read(path).map_err(|why| format!("{}: {why}", path.display()))?;
            let aside = free_aside(path, &there);
            fs::write(&aside, there).map_err(|why| format!("{}: {why}", aside.display()))?;
        }
        held.set_aside = false;
        let mut part = path.as_os_str().to_owned();
        part.push(".part");
        let part = PathBuf::from(part);
        let contents = text(settings);
        for target in [path, &backup(path)] {
            fs::write(&part, &contents).map_err(|why| format!("{}: {why}", part.display()))?;
            fs::rename(&part, target).map_err(|why| format!("{}: {why}", target.display()))?;
        }
        Ok(())
    }
}

impl SettingsFile {
    /// What the file is to hold: what waits done on what it has by now, which
    /// may be another app's. This app goes on with its own, `now`.
    fn merged(&self, held: &mut Held, now: &DeviceSettings) -> DeviceSettings {
        let Some(path) = self.path.as_deref().filter(|path| path.exists()) else {
            return now.clone();
        };
        let (mut there, trouble) = read(path, &held.settings);
        held.set_aside = trouble.is_some();
        for action in &held.waiting {
            match there.apply(action, &self.is_action) {
                Ok(next) => there = next,
                // The key profile it's about went there: ours, and that is kept aside.
                Err(_) => {
                    there.key_bindings = now.key_bindings.clone();
                    held.set_aside = true;
                }
            }
        }
        there
    }
}

impl DeviceSettingsStore for SettingsFile {
    fn settings(&self) -> DeviceSettings {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).settings.clone()
    }

    fn change(&self, action: DeviceAction) -> Result<DeviceSettings, KeyError> {
        let mut held = self.held.lock().unwrap_or_else(PoisonError::into_inner);
        let now = held.settings.apply(&action, &self.is_action)?;
        held.waiting.push(action);
        let _claim = self.path.as_deref().and_then(claim);
        let kept = self.merged(&mut held, &now);
        held.settings = now;
        held.trouble = self.keep(&mut held, &kept).err();
        if held.trouble.is_none() {
            held.waiting.clear();
        }
        Ok(held.settings.clone())
    }

    fn trouble(&self) -> Option<String> {
        self.held.lock().unwrap_or_else(PoisonError::into_inner).trouble.clone()
    }
}

#[cfg(test)]
mod tests;
