//! Ignition's last open setlist (as Signal's `last-rig.json`): written
//! each time a set opens, with the library folders it came from; a plain
//! start (no `--setlist`, no session named) opens it again, those folders
//! the library's unless the environment names others. Nothing remembered:
//! Home, the main area. `--setlist` always wins.
//!
//! With it, the show's setup it last ran with (the USB DMX port, the Live
//! it followed, or its own clock): a plain start (double-clicking the app)
//! is show-ready as the last one was; a flag given wins.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file, in Studio's config folder beside `device.styx`.
pub const FILE: &str = "ignition-last-setlist.json";

/// A set remembered: its id and the library it was opened from.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LastSet {
    pub setlist: String,
    #[serde(default)]
    pub songs: Option<PathBuf>,
    #[serde(default)]
    pub setlists: Option<PathBuf>,
    #[serde(default, flatten)]
    pub setup: Setup,
}

/// The show's setup a launch ran with.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Setup {
    /// The USB DMX port (`--dmx-usb`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmx_usb: Option<String>,
    /// The node universe 1 goes to (`--dmx-to`), on another machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dmx_to: Option<String>,
    /// The Live followed (`--follow-ableton`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follow_ableton: Option<String>,
    /// Its own clock (`--own-clock`): following nothing.
    #[serde(default, skip_serializing_if = "core::ops::Not::not")]
    pub own_clock: bool,
}

impl Setup {
    /// The setup `args` (a launch's, defaults first: the last of a flag
    /// wins) run with, on its own clock or not.
    #[must_use]
    pub fn of(args: &[String], own_clock: bool) -> Setup {
        let last = |flag: &str| args.iter().rposition(|arg| arg == flag).and_then(|at| args.get(at + 1)).cloned();
        Setup {
            dmx_usb: last("--dmx-usb"),
            dmx_to: last("--dmx-to").filter(|to| !on_this_machine(to)),
            follow_ableton: if own_clock { None } else { last("--follow-ableton") },
            own_clock,
        }
    }

    /// This setup, with the node `before` had when universe 1 was `given` to
    /// a viewer on this machine: looked at here once, the rig's node is
    /// still what the next plain start sends to.
    #[must_use]
    pub fn after(mut self, before: Option<&Setup>, given: &[String]) -> Setup {
        let viewed = given.iter().rposition(|arg| arg == "--dmx-to").and_then(|at| given.get(at + 1));
        if viewed.is_some_and(|to| on_this_machine(to)) {
            self.dmx_to = before.and_then(|before| before.dmx_to.clone());
        }
        self
    }

    /// For a plain start (`given` names no set or session): the flags of
    /// this setup `given` doesn't have, and whether it's on its own clock.
    /// Not a plain start: nothing, as given.
    #[must_use]
    pub fn restored(&self, given: &[String], own_clock: bool) -> (Vec<String>, bool) {
        if !bare(given) {
            return (Vec::new(), own_clock);
        }
        let has = |flag: &str| given.iter().any(|arg| arg == flag);
        let follows = has("--follow-ableton") || has("--follow-session");
        let own_clock = own_clock || (self.own_clock && !follows);
        // The rig is the show machine's window's: an agent's copy beside it
        // would hold its USB port, or send to its node.
        if helper(given) {
            return (Vec::new(), own_clock);
        }
        let mut flags = Vec::new();
        if let Some(port) = self.dmx_usb.as_ref().filter(|_| !has("--dmx-usb")) {
            flags.extend(["--dmx-usb".to_owned(), port.clone()]);
        }
        if let Some(node) = self.dmx_to.as_ref().filter(|_| !has("--dmx-to")) {
            flags.extend(["--dmx-to".to_owned(), node.clone()]);
        }
        // A Live on this machine was every launch's default until Ignition
        // opened on its own clock: never brought back (another machine's is).
        if let Some(host) = self
            .follow_ableton
            .as_ref()
            .filter(|host| !follows && !own_clock && !on_this_machine(host))
        {
            flags.extend(["--follow-ableton".to_owned(), host.clone()]);
        }
        (flags, own_clock)
    }
}

/// Whether `host` names this machine (a Live followed here).
fn on_this_machine(host: &str) -> bool {
    matches!(host.split(':').next().unwrap_or(host), "127.0.0.1" | "localhost" | "::1")
}

impl LastSet {
    /// What it says for one of the library's variables, when it knows.
    #[must_use]
    pub fn env(&self, name: &str) -> Option<String> {
        let path = match name {
            studio_config::ENV_SONGS => self.songs.as_ref(),
            studio_config::ENV_SETLISTS => self.setlists.as_ref(),
            _ => None,
        };
        path.map(|path| path.to_string_lossy().into_owned())
    }
}

/// The file named instead of this machine's: the gallery's, whose app
/// neither opens your last set nor leaves its own as yours.
pub const FILE_ENV: &str = "STUDIO_LAST_SETLIST";

/// Where the file is: `$STUDIO_LAST_SETLIST`, else this machine's.
#[must_use]
pub fn file() -> Option<PathBuf> {
    if let Some(named) = std::env::var_os(FILE_ENV) {
        return Some(PathBuf::from(named));
    }
    dirs::config_dir().map(|dir| dir.join("studio").join(FILE))
}

/// The set remembered in `text`, if it reads and names one.
#[must_use]
pub fn parse(text: &str) -> Option<LastSet> {
    serde_json::from_str::<LastSet>(text)
        .ok()
        .filter(|last| !last.setlist.trim().is_empty())
}

/// Whether `given` is an agent's own Ignition (`ignition mcp --start`,
/// `--library`): no window and no clock.
#[must_use]
pub fn helper(given: &[String]) -> bool {
    let has = |flag: &str| given.iter().any(|arg| arg == flag);
    has("--headless") && has("--offline")
}

/// Whether `given` (the launch's own arguments) is a plain start: no set
/// and no session or project named.
#[must_use]
pub fn bare(given: &[String]) -> bool {
    !given
        .iter()
        .any(|arg| arg == "--setlist" || super::is_project_file(Path::new(arg)) || Path::new(arg).is_dir())
}

/// `--setlist`, for the set remembered: one that doesn't open any more (its
/// file or its songs gone, the drive not mounted) leaves the app on Home, where
/// one asked for by name ends the launch.
pub const AGAIN: &str = "--setlist-again";

/// The launch arguments with the remembered set opened, when `given` is a
/// plain start and one is remembered; else as they were, and none used.
#[must_use]
pub fn opened(args: Vec<String>, given: &[String], last: Option<LastSet>) -> (Vec<String>, Option<LastSet>) {
    match last.filter(|_| bare(given)) {
        Some(last) => {
            let mut args = args;
            args.push(AGAIN.to_owned());
            args.push(last.setlist.clone());
            (args, Some(last))
        }
        None => (args, None),
    }
}

// layout:allow(static) the library folders this Ignition opened, set once at launch, read each time a set opens to remember it with them
static FOLDERS: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();

// layout:allow(static) the show setup this Ignition launched with, set once at launch, written beside the last set each time one opens
static SETUP: OnceLock<Setup> = OnceLock::new();

/// This process's show setup, remembered with each set opened.
pub fn keep_setup(setup: Setup) {
    let _ = SETUP.set(setup); // Once: set at launch.
}

/// This process remembers sets from now on, with these library folders
/// (Ignition's launch, once its configuration is read).
pub fn keep_folders(songs: PathBuf, setlists: PathBuf) {
    let _ = FOLDERS.set((songs, setlists)); // Once: the library doesn't change under a running app.
}

/// Set `setlist` remembered as the last open, when this process keeps
/// them ([`keep_folders`]); unchanged text isn't written again. A write
/// that fails is said in the log and changes nothing else.
pub fn remember(setlist: &str) {
    let (Some((songs, setlists)), Some(path)) = (FOLDERS.get(), file()) else {
        return;
    };
    let last = LastSet {
        setlist: setlist.to_owned(),
        songs: Some(songs.clone()),
        setlists: Some(setlists.clone()),
        setup: SETUP.get().cloned().unwrap_or_default(),
    };
    let Ok(text) = serde_json::to_string_pretty(&last) else { return };
    if std::fs::read_to_string(&path).ok().as_deref() == Some(text.as_str()) {
        return;
    }
    let written = path
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::write(&path, text));
    if let Err(why) = written {
        tracing::warn!(%why, path = %path.display(), "the last open setlist wasn't remembered");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| (*word).to_owned()).collect()
    }

    fn recital() -> LastSet {
        LastSet {
            setlist: "recital".into(),
            songs: Some("/data/Songs".into()),
            setlists: Some("/data/Setlists".into()),
            setup: Setup::default(),
        }
    }

    /// A show launch's setup, remembered and read back; a plain start gets
    /// what it didn't give, a flag given wins, a named set gets nothing.
    #[test]
    fn a_plain_start_is_show_ready_as_the_last_launch_was() {
        let show = strings(&[
            "--reference",
            "--follow-ableton",
            "127.0.0.1",
            "--follow-ableton",
            "192.168.8.174",
            "--dmx-usb",
            "/dev/cu.usbserial-B003M6ML",
            "--setlist",
            "recital",
        ]);
        let setup = Setup::of(&show, false);
        assert_eq!(
            setup,
            Setup {
                dmx_usb: Some("/dev/cu.usbserial-B003M6ML".into()),
                dmx_to: None,
                follow_ableton: Some("192.168.8.174".into()),
                own_clock: false
            }
        );
        let text = serde_json::to_string(&LastSet {
            setup: setup.clone(),
            ..recital()
        })
        .unwrap();
        assert_eq!(parse(&text).unwrap().setup, setup, "kept in the same file");
        assert_eq!(
            parse(r#"{"setlist":"recital"}"#).unwrap().setup,
            Setup::default(),
            "an older file reads"
        );
        assert_eq!(
            setup.restored(&[], false),
            (
                strings(&["--dmx-usb", "/dev/cu.usbserial-B003M6ML", "--follow-ableton", "192.168.8.174"]),
                false
            )
        );
        assert_eq!(
            setup.restored(&strings(&["--dmx-usb", "/dev/x"]), false).0,
            strings(&["--follow-ableton", "192.168.8.174"]),
            "a flag given wins"
        );
        assert_eq!(
            setup.restored(&strings(&["--setlist", "other"]), false),
            (Vec::new(), false),
            "a set named: as given"
        );
        let own = Setup::of(&strings(&["--dmx-usb", "/dev/x"]), true);
        assert_eq!(
            own.restored(&[], false),
            (strings(&["--dmx-usb", "/dev/x"]), true),
            "its own clock again, following nothing"
        );
        let node = Setup::of(&strings(&["--dmx-to", "10.0.0.7", "--own-clock"]), true);
        assert_eq!(node.restored(&[], false).0, strings(&["--dmx-to", "10.0.0.7"]), "the node again");
        assert!(node.restored(&strings(&["--dmx-to", "10.0.0.8"]), false).0.is_empty());
        let viewer = Setup::of(&strings(&["--dmx-to", "127.0.0.1:15568"]), true);
        assert_eq!(viewer.dmx_to, None, "a viewer here isn't a rig");
        // The old default (a Live on this machine) isn't brought back: Ignition opens on its own clock.
        let here = Setup {
            dmx_usb: None,
            dmx_to: None,
            follow_ableton: Some("127.0.0.1".into()),
            own_clock: false,
        };
        assert_eq!(
            here.restored(&[], false),
            (Vec::new(), false),
            "this machine's Live: not remembered"
        );
    }

    /// A look at the lights in a viewer here doesn't forget the rig's node.
    #[test]
    fn a_viewer_here_leaves_the_node_remembered() {
        let before = Setup::of(&strings(&["--dmx-to", "10.0.0.7"]), true);
        let after = |given: &[&str]| Setup::of(&strings(given), true).after(Some(&before), &strings(given)).dmx_to;
        assert_eq!(after(&["--dmx-to", "127.0.0.1:15568"]).as_deref(), Some("10.0.0.7"));
        assert_eq!(after(&["--dmx-to", "10.0.0.8"]).as_deref(), Some("10.0.0.8"));
        assert_eq!(after(&[]), None);
    }

    /// An agent's headless Ignition leaves the rig to the one with the window.
    #[test]
    fn an_agents_copy_takes_no_output() {
        let setup = Setup {
            dmx_usb: Some("/dev/ttyUSB0".into()),
            dmx_to: Some("10.0.0.7".into()),
            ..Setup::default()
        };
        assert_eq!(setup.restored(&strings(&["--headless", "--keep"]), true).0.len(), 4);
        let given = strings(&["--headless", "--keep", "--offline"]);
        assert_eq!(setup.restored(&given, true), (Vec::new(), true));
    }

    #[test]
    fn a_plain_start_opens_the_set_remembered() {
        let given = strings(&["--dmx-usb", "/dev/cu.usbserial-X"]);
        let (args, used) = opened(strings(&["--reference"]), &given, Some(recital()));
        assert_eq!(args, strings(&["--reference", AGAIN, "recital"]));
        assert_eq!(used, Some(recital()));
    }

    #[test]
    fn a_set_named_wins_and_nothing_remembered_opens_home() {
        let given = strings(&["--setlist", "other"]);
        assert_eq!(opened(given.clone(), &given, Some(recital())), (given, None));
        assert_eq!(opened(Vec::new(), &[], None), (Vec::new(), None));
    }

    #[test]
    fn a_project_named_in_any_case_or_format_is_not_a_plain_start() {
        for named in [
            "Song.rpp",
            "coco x ibm multi.RPP",
            "Live Set.als",
            "Mix.ptx",
            "Song.dawproject",
            "Take.SESSION",
        ] {
            assert!(!bare(&strings(&[named])), "{named}");
        }
        assert!(bare(&strings(&["--offline"])));
    }

    #[test]
    fn the_remembered_folders_fill_the_library_and_a_bad_file_is_none() {
        let last = parse(r#"{"setlist":"recital","songs":"/data/Songs","setlists":"/data/Setlists"}"#).expect("reads");
        assert_eq!(last.env(studio_config::ENV_SONGS).as_deref(), Some("/data/Songs"));
        assert_eq!(last.env("STUDIO_PERSON"), None);
        assert_eq!(parse(r#"{"setlist":" "}"#), None);
        assert_eq!(parse("not json"), None);
    }
}
