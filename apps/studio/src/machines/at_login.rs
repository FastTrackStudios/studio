//! "Reachable when Session is closed": the doorkeeper started when the
//! person logs in to this computer, and kept going.
//!
//! On Linux that's a unit of the person's own systemd, and whether it's
//! switched on is whether systemd has it to start: nothing else is kept.
//! There is none until a person turns it on, and none after they turn it off.

use std::{
    io,
    path::{Path, PathBuf},
    process::Command,
};

const UNIT: &str = "session-home.service";
const WANTED_BY: &str = "default.target";

/// The person's systemd, as this needs it.
pub(super) struct AtLogin {
    /// Where their own units are.
    units: PathBuf,
    ask: fn(&[&str]) -> Result<(), String>,
}

/// None where the computer can't be told so: a Mac's isn't made yet, and a
/// phone's apps aren't there while they're closed.
pub(super) fn here() -> Option<AtLogin> {
    let runs = cfg!(target_os = "linux") && !cfg!(feature = "phone") && Path::new("/run/systemd/system").is_dir();
    let units = dirs::config_dir().filter(|_| runs)?.join("systemd/user");
    Some(AtLogin { units, ask: systemctl })
}

fn systemctl(asks: &[&str]) -> Result<(), String> {
    let said = Command::new("systemctl").arg("--user").args(asks).output();
    let said = said.map_err(|why| format!("systemd couldn't be asked: {why}"))?;
    if said.status.success() {
        return Ok(());
    }
    let why = String::from_utf8_lossy(&said.stderr);
    Err(format!("systemd wouldn't: {}", why.trim()))
}

impl AtLogin {
    pub(super) fn is_on(&self) -> bool {
        self.units.join(format!("{WANTED_BY}.wants")).join(UNIT).is_symlink()
    }

    /// Start `command` when the person logs in, and now; or never again.
    pub(super) fn turn(&self, on: bool, command: &Path) -> Result<(), String> {
        let unit = self.units.join(UNIT);
        if on {
            let text = unit_of(command)?;
            std::fs::create_dir_all(&self.units)
                .and_then(|()| std::fs::write(&unit, text))
                .map_err(|why| format!("{} couldn't be written: {why}", unit.display()))?;
            (self.ask)(&["daemon-reload"])?;
            return (self.ask)(&["enable", "--now", UNIT]);
        }
        if self.is_on() || unit.exists() {
            (self.ask)(&["disable", "--now", UNIT])?;
        }
        match std::fs::remove_file(&unit) {
            Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(format!("{} is still there: {why}", unit.display())),
            _ => {}
        }
        (self.ask)(&["daemon-reload"])
    }
}

/// The song open in a Session it started is written before that ends, so it's
/// given time to.
fn unit_of(command: &Path) -> Result<String, String> {
    if !command.is_file() {
        return Err(format!(
            "{} isn't there any more: quit Session, open it again and turn this on then",
            command.display()
        ));
    }
    let named = command.to_str().filter(|path| !path.contains(['"', '\\', '\n', '$']));
    let named = named.ok_or_else(|| format!("systemd can't start {}: its name has signs it doesn't take", command.display()))?;
    let named = named.replace('%', "%%");
    Ok(format!(
        "# Written by Session: Settings, Devices & Sharing, \"Reachable when Session is closed\".\n\
         [Unit]\n\
         Description=Session, reachable from your other devices while it's closed\n\
         \n\
         [Service]\n\
         ExecStart=\"{named}\" home --as \"{named}\"\n\
         Restart=on-failure\n\
         RestartSec=5\n\
         TimeoutStopSec=60\n\
         \n\
         [Install]\n\
         WantedBy={WANTED_BY}\n"
    ))
}

/// What starts this program: the command an install left in `bin`, which
/// leads to the newest one, when this is one of those it has led to; else
/// `me`, the program itself.
pub(super) fn command(bin: Option<&Path>, me: &Path) -> PathBuf {
    // What Linux calls a program whose file was replaced since it started.
    let me = me.to_str().and_then(|me| me.strip_suffix(" (deleted)")).map_or(me, Path::new);
    let installs = |program: &Path| program.canonicalize().ok()?.parent()?.parent().map(Path::to_path_buf);
    let name = me.file_name().unwrap_or_default();
    let installed = bin.map(|bin| bin.join(name));
    installed
        .filter(|installed| installs(installed).is_some_and(|there| me.parent().and_then(Path::parent) == Some(&there)))
        .unwrap_or_else(|| me.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, os::unix::fs::symlink};

    thread_local! {
        static ASKED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    }

    fn noted(asks: &[&str]) -> Result<(), String> {
        ASKED.with(|asked| asked.borrow_mut().push(asks.join(" ")));
        Ok(())
    }

    #[test]
    fn it_is_there_once_a_person_turns_it_on_and_gone_when_they_turn_it_off() {
        let root = tempfile::tempdir().unwrap();
        let login = AtLogin {
            units: root.path().join("systemd/user"),
            ask: noted,
        };
        let command = &root.path().join("session");
        assert!(!login.is_on());
        login.turn(false, command).expect("nothing to turn off");
        assert!(login.turn(true, command).is_err(), "a program that isn't there");
        assert!(!login.units.exists());
        std::fs::write(command, "").unwrap();
        assert_eq!(ASKED.take(), ["daemon-reload"]);

        login.turn(true, command).unwrap();
        assert_eq!(ASKED.take(), ["daemon-reload", "enable --now session-home.service"]);
        let unit = login.units.join(UNIT);
        let text = std::fs::read_to_string(&unit).unwrap();
        let starts = format!("ExecStart=\"{0}\" home --as \"{0}\"\n", command.display());
        assert!(text.contains(&starts), "{text}");
        // What systemd does when it's asked to.
        let wants = login.units.join("default.target.wants");
        std::fs::create_dir(&wants).unwrap();
        symlink(&unit, wants.join(UNIT)).unwrap();
        assert!(login.is_on());

        login.turn(false, command).unwrap();
        assert_eq!(ASKED.take(), ["disable --now session-home.service", "daemon-reload"]);
        assert!(!unit.exists());
    }

    #[test]
    fn a_folder_systemd_would_read_otherwise_is_written_as_it_is_or_refused() {
        let root = tempfile::tempdir().unwrap();
        let unit = |name: &str| {
            let command = root.path().join(name);
            std::fs::write(&command, "").unwrap();
            unit_of(&command)
        };
        let text = unit("a 100% b").unwrap();
        assert!(text.contains("/a 100%% b\" home"), "{text}");
        assert!(unit("a \"b\"").is_err());
        assert!(unit("$a").is_err());
    }

    #[test]
    fn an_installed_session_is_started_by_the_command_that_leads_to_the_newest() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let bin = root.join("bin");
        std::fs::create_dir(&bin).unwrap();
        for build in ["old", "new"] {
            std::fs::create_dir_all(root.join("installs").join(build)).unwrap();
            for file in ["session", "run-session"] {
                std::fs::write(root.join("installs").join(build).join(file), "").unwrap();
            }
        }
        let (old, newest) = (root.join("installs/old/session"), root.join("installs/new/run-session"));
        assert_eq!(command(Some(&bin), &old), old, "none is installed");
        symlink(newest, bin.join("session")).unwrap();
        assert_eq!(command(Some(&bin), &old), bin.join("session"));
        let replaced = PathBuf::from(format!("{} (deleted)", old.display()));
        assert_eq!(command(Some(&bin), &replaced), bin.join("session"));
        assert_eq!(command(None, &replaced), old, "by its own name");
        let built = root.join("target/debug/session");
        assert_eq!(command(Some(&bin), &built), built, "one that was built here isn't it");
        assert_eq!(command(None, &built), built);
    }
}
