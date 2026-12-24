//! `studio-connect-ableton`: Studio Link (a Live Control Surface script)
//! put into every Ableton Live User Library on this computer, from inside
//! this one file, so a friend runs one download and nothing else: Live
//! brings its own Python.
//!
//! Where it looks ([`libraries`]): the default User Library (Mac
//! `~/Music/Ableton/User Library`, Windows `%USERPROFILE%\Documents\Ableton\User Library`),
//! and the one each Live 11 or later names in its Preferences
//! (`Library.cfg`), for a library moved elsewhere. Into each:
//! `Remote Scripts/Studio_Link`, an earlier install moved to
//! `Studio Link backups/` first (its settings.json, where Studio is,
//! carried into the new one).

use std::{
    io,
    path::{Path, PathBuf},
};

/// The script's folder in Remote Scripts (Live imports it by name: no
/// space; Live shows it as "Studio Link").
pub const FOLDER: &str = "Studio_Link";
/// Where earlier installs go, in the User Library (out of Remote Scripts,
/// where Live would try to load them).
pub const BACKUPS: &str = "Studio Link backups";
/// What a Studio said, kept across installs.
pub const SETTINGS: &str = "settings.json";

macro_rules! script {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("../../../features/session/transport-link/midi-sync/ableton/Studio_Link/", $name)))),*]
    };
}

/// The script, every file Live loads (not its tests).
pub const FILES: &[(&str, &[u8])] = script!["__init__.py", "config.py", "osc.py", "ports.py", "settings.py", "studio_link.py"];

/// Which computer this is, for where Live keeps things.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    Mac,
    Windows,
}

/// Where this user's things are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Home {
    pub system: System,
    /// `$HOME`, or `%USERPROFILE%`.
    pub home: PathBuf,
    /// `%APPDATA%` (Windows only).
    pub app_data: Option<PathBuf>,
}

impl Home {
    /// The default User Library.
    pub fn default_library(&self) -> PathBuf {
        match self.system {
            System::Mac => self.home.join("Music/Ableton/User Library"),
            System::Windows => self.home.join("Documents").join("Ableton").join("User Library"),
        }
    }

    /// The folder holding each Live version's Preferences folder.
    fn preferences(&self) -> Option<PathBuf> {
        match self.system {
            System::Mac => Some(self.home.join("Library/Preferences/Ableton")),
            System::Windows => self.app_data.as_ref().map(|data| data.join("Ableton")),
        }
    }

    /// One Live version's `Library.cfg`, from its folder there.
    fn library_cfg(&self, live: &Path) -> PathBuf {
        match self.system {
            System::Mac => live.join("Library.cfg"),
            System::Windows => live.join("Preferences").join("Library.cfg"),
        }
    }
}

/// A User Library, and the Lives that use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Library {
    pub path: PathBuf,
    pub lives: Vec<String>,
}

/// A Live version folder's major version ("Live 12.1.5" is 12), if it's one.
fn major(folder: &str) -> Option<u32> {
    folder.strip_prefix("Live ")?.split(['.', ' ']).next()?.parse().ok()
}

/// XML's five entities, undone.
fn unescape(text: &str) -> String {
    text.replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&")
}

/// The `Value` of the first `<name Value="..."/>` in `xml`.
fn value<'a>(xml: &'a str, name: &str) -> Option<&'a str> {
    let at = xml.find(&format!("<{name} "))?;
    let rest = &xml[at..];
    let start = rest.find("Value=\"")? + "Value=\"".len();
    let end = rest[start..].find('"')?;
    Some(&rest[start..start + end])
}

/// The User Library a `Library.cfg` names: its `<UserLibrary>`'s project
/// path, joined to the project name when the path is its parent (older
/// Lives write them apart).
pub fn library_in_cfg(cfg: &str) -> Option<PathBuf> {
    let start = cfg.find("<UserLibrary>")?;
    let block = &cfg[start..start + cfg[start..].find("</UserLibrary>")?];
    let path = unescape(value(block, "ProjectPath")?);
    let path = path.trim_end_matches(['/', '\\']);
    if path.is_empty() {
        return None;
    }
    let name = value(block, "ProjectName").map(unescape).filter(|name| !name.is_empty());
    let last = path.rsplit(['/', '\\']).next().unwrap_or(path);
    Some(match name {
        Some(name) if name != last => Path::new(path).join(name),
        _ => PathBuf::from(path),
    })
}

/// Every User Library here: the default one (when it's there, or when no
/// Live says another), and each Live 11 or later's, once each.
pub fn libraries(home: &Home) -> Vec<Library> {
    fn add(found: &mut Vec<Library>, path: PathBuf, live: Option<String>) {
        match found.iter_mut().find(|library| library.path == path) {
            Some(library) => library.lives.extend(live),
            None => found.push(Library {
                path,
                lives: live.into_iter().collect(),
            }),
        }
    }
    let mut found: Vec<Library> = Vec::new();
    let mut lives: Vec<String> = home
        .preferences()
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| major(name).is_some_and(|major| major >= 11))
        .collect();
    lives.sort();
    for live in lives {
        let cfg = home.preferences().map(|folder| home.library_cfg(&folder.join(&live)));
        let named = cfg
            .and_then(|cfg| std::fs::read_to_string(cfg).ok())
            .and_then(|text| library_in_cfg(&text));
        add(&mut found, named.unwrap_or_else(|| home.default_library()), Some(live));
    }
    let default = home.default_library();
    if found.is_empty() || default.is_dir() {
        add(&mut found, default, None);
    }
    found
}

/// A moment as `YYYYMMDD-HHMMSS` (UTC), for a backup's name.
pub fn stamp(seconds_since_1970: u64) -> String {
    let (days, of_day) = ((seconds_since_1970 / 86_400) as i64, seconds_since_1970 % 86_400);
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        of_day / 3_600,
        of_day / 60 % 60,
        of_day % 60
    )
}

/// What an install or uninstall did in one library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub script: PathBuf,
    /// Where an earlier install went.
    pub kept: Option<PathBuf>,
    /// Where it sends, carried from the earlier install.
    pub carried_settings: bool,
}

/// An earlier install in `library` moved to its backups (`why` names it).
fn keep_earlier(library: &Path, why: &str, stamp: &str) -> io::Result<Option<PathBuf>> {
    let script = library.join("Remote Scripts").join(FOLDER);
    if !script.exists() {
        return Ok(None);
    }
    // Twice in one second: the second gets a number.
    let named = |n: u32| {
        library.join(BACKUPS).join(if n == 0 {
            format!("{why} {stamp}")
        } else {
            format!("{why} {stamp} ({n})")
        })
    };
    let kept = (0..).map(named).find(|kept| !kept.exists()).expect("a free name");
    std::fs::create_dir_all(&kept)?;
    let to = kept.join(FOLDER);
    std::fs::rename(&script, &to)?;
    Ok(Some(to))
}

/// Studio Link put into `library`: an earlier one kept first, its
/// settings carried over.
pub fn install(library: &Path, stamp: &str) -> io::Result<Done> {
    let kept = keep_earlier(library, "before", stamp)?;
    let script = library.join("Remote Scripts").join(FOLDER);
    std::fs::create_dir_all(&script)?;
    for (name, bytes) in FILES {
        std::fs::write(script.join(name), bytes)?;
    }
    let earlier_settings = kept.as_ref().map(|kept| kept.join(SETTINGS)).filter(|settings| settings.is_file());
    if let Some(settings) = &earlier_settings {
        std::fs::copy(settings, script.join(SETTINGS))?;
    }
    Ok(Done {
        script,
        kept,
        carried_settings: earlier_settings.is_some(),
    })
}

/// Studio Link taken out of `library` (kept in its backups), if it was there.
pub fn uninstall(library: &Path, stamp: &str) -> io::Result<Option<Done>> {
    let script = library.join("Remote Scripts").join(FOLDER);
    Ok(keep_earlier(library, "removed", stamp)?.map(|kept| Done {
        script,
        kept: Some(kept),
        carried_settings: false,
    }))
}

/// What the person does next, in Live.
pub const NEXT: &str = "Last step, in Ableton Live:
  1. Quit Live and open it again (Live finds new scripts when it starts).
  2. Open Settings (Preferences on Windows) > Link, Tempo & MIDI.
  3. In a free Control Surface slot pick \"Studio Link\"; leave Input and Output at None.
  4. Tell the person running Studio this computer's IP address
     (Mac: System Settings > Wi-Fi or Network > Details; Windows: Settings > Network > Properties).
     They run: studio connect-ableton <that address>";

#[cfg(test)]
mod tests;
