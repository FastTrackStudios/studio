//! Macros as files: one a file, `<name>.macro.styx`, a step a line, so one
//! can be read, sent to someone and kept beside a song.
//!
//! - [`text`] and [`of_text`]: a macro written, and read back as it was
//!   (but for a number like `-6.0`, which reads as the whole number `-6`).
//! - [`write`]: put in a folder, never over a different one ([`WriteError`]).
//! - [`read`], [`folder`]: one from a file; every one in a folder, and what
//!   isn't one, said.
//!
//! Whether its steps are actions here is `macros::checked`'s, and whether it
//! may run is a person's (`macros::Found::unread`).

use std::path::{Path, PathBuf};

use macros::Macro;
use styx_tree::{Payload, Value};

#[cfg(test)]
mod tests;

/// What a macro's file ends in.
pub const ENDING: &str = ".macro.styx";
/// The folder a song, or a device, keeps them in.
pub const FOLDER: &str = "macros";
/// The format's version, on the file's first line.
pub const VERSION: &str = "1";
/// The longest file read: a macro is its 200 steps at most.
const LONGEST: u64 = 1 << 20;

/// `one` as its file.
#[must_use]
pub fn text(one: &Macro) -> String {
    let lines = |values: Vec<String>| values.iter().map(|value| format!("  {value}\n")).collect::<String>();
    let mut out = format!("version {VERSION}\nname {}\n", session_text::value_text(&one.name));
    if !one.says.is_empty() {
        out += &format!("says {}\n", session_text::value_text(&one.says));
    }
    out += &format!("on_refusal {}\n", session_text::value_text(&one.on_refusal));
    if !one.params.is_empty() {
        out += &format!("params (\n{})\n", lines(one.params.iter().map(session_text::value_text).collect()));
    }
    out += &format!("steps (\n{})\n", lines(one.steps.iter().map(session_text::value_text).collect()));
    out
}

/// The macro `text` is, or why it isn't one.
pub fn of_text(text: &str) -> Result<Macro, String> {
    let root = styx_tree::parse(text).map_err(|why| format!("it isn't Styx: {why}"))?;
    let Some(Payload::Object(object)) = &root.payload else {
        return Err("it has no fields".into());
    };
    let field = |name: &str| {
        let is = |key: &Value| matches!(&key.payload, Some(Payload::Scalar(key)) if key.text == name);
        object.entries.iter().find(|entry| is(&entry.key)).map(|entry| &entry.value)
    };
    match field("version").map(|value| &value.payload) {
        Some(Some(Payload::Scalar(version))) if version.text == VERSION => {}
        Some(_) => return Err("it's from a newer version of the app".into()),
        None => return Err("it has no version".into()),
    }
    fn read<T: serde::de::DeserializeOwned>(name: &str, value: &Value) -> Result<T, String> {
        session_text::value_of(value).map_err(|why| format!("{name}: {why}"))
    }
    fn or_none<T: serde::de::DeserializeOwned + Default>(name: &str, value: Option<&Value>) -> Result<T, String> {
        value.map_or_else(|| Ok(T::default()), |value| read(name, value))
    }
    Ok(Macro {
        name: read("name", field("name").ok_or("it has no name")?)?,
        says: or_none("says", field("says"))?,
        params: or_none("params", field("params"))?,
        steps: read("steps", field("steps").ok_or("it has no steps")?)?,
        on_refusal: or_none("on_refusal", field("on_refusal"))?,
    })
}

/// The macro in `file`, or why there's none.
pub fn read(file: &Path) -> Result<Macro, String> {
    let about = std::fs::metadata(file).map_err(|why| why.to_string())?;
    if !about.is_file() || about.len() > LONGEST {
        return Err("it's no macro's file".into());
    }
    of_text(&std::fs::read_to_string(file).map_err(|why| why.to_string())?)
}

/// Every macro's file in `folder`, by its name there, read. None is there
/// while the folder isn't.
#[must_use]
pub fn folder(folder: &Path) -> Vec<(PathBuf, Result<Macro, String>)> {
    let Ok(files) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut files: Vec<PathBuf> = files
        .filter_map(|file| Some(file.ok()?.path()))
        .filter(|file| file.file_name().is_some_and(|name| name.to_string_lossy().ends_with(ENDING)))
        .collect();
    files.sort();
    files.into_iter().map(|file| (file.clone(), read(&file))).collect()
}

/// Why a macro's file wasn't written.
#[derive(Debug)]
pub enum WriteError {
    /// A different macro is in this file.
    Taken(PathBuf),
    Io(PathBuf, std::io::Error),
}

/// `one` in a file of its own in `folder`, made if it isn't there. Written
/// already, it's left as it is; a different macro there isn't written over.
pub fn write(folder: &Path, one: &Macro) -> Result<PathBuf, WriteError> {
    use std::io::Write as _;
    let slug = macros::slug(&one.name);
    let file = folder.join(format!("{}{ENDING}", if slug.is_empty() { "macro" } else { &slug }));
    let io = |why| WriteError::Io(file.clone(), why);
    std::fs::create_dir_all(folder).map_err(io)?;
    match std::fs::File::create_new(&file) {
        Ok(mut new) => new.write_all(text(one).as_bytes()).map_err(io)?,
        Err(why) if why.kind() == std::io::ErrorKind::AlreadyExists => {
            // As it reads back: `-6.0` is written `-6`, a whole number.
            if read(&file) != of_text(&text(one)) {
                return Err(WriteError::Taken(file));
            }
        }
        Err(why) => return Err(io(why)),
    }
    Ok(file)
}
