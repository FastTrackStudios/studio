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
    format!(
        "version {VERSION}\nkey_bindings {}\ntransport {}\nrender_ahead {}\noutput {}\n",
        session_text::value_text(&settings.key_bindings),
        session_text::value_text(&settings.transport),
        session_text::value_text(&settings.render_ahead),
        session_text::value_text(&settings.output),
    )
}

/// The settings at `path`, and what didn't read: that is as `before` has it, all of it with no file.
fn read(path: &Path, before: &DeviceSettings) -> (DeviceSettings, Option<String>) {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(why) if why.kind() == std::io::ErrorKind::NotFound => return (before.clone(), None),
        Err(why) => return (before.clone(), Some(format!("{}: {why}", path.display()))),
    };
    let (settings, unread) = read_text(&text, before);
    let trouble = (!unread.is_empty()).then(|| {
        format!(
            "{}: {}; those are their defaults now, and the file is kept as {} when next written",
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
    (settings, unread)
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
        fs::write(&part, text(settings)).map_err(|why| format!("{}: {why}", part.display()))?;
        fs::rename(&part, path).map_err(|why| format!("{}: {why}", path.display()))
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
