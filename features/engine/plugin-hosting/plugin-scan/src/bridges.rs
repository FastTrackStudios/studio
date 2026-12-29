//! What reading a plug-in leaves running, ended with it.
//!
//! A Windows plug-in on Linux is a small library that starts a Wine
//! process of its own (yabridge's `yabridge-host`) to run the plug-in in.
//! That process is not the helper's child by the time it runs, so ending
//! the helper leaves it: a scan of a folder of them left one behind for
//! each. [`overseen`] runs the reading as its child, takes in every process
//! the reading loses, and ends the bridges among them before it answers.
//!
//! Only bridges are ended. The first Wine program of a session also starts
//! Wine's own services (`wineserver`, `services.exe`), which every other
//! Windows program the person runs shares: those are left alone, and so is
//! a bridge's group host (`yabridge-host group`), which other plug-ins use.

use std::{
    collections::BTreeMap,
    io::{self, Read},
    path::Path,
    process::{Command, ExitStatus},
    sync::mpsc::{self, RecvTimeoutError},
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, getpid, getppid, kill_process, set_child_subreaper};

/// How often the reading, and the bridges being ended, are looked at.
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// How long a bridge has to end by itself once asked, before it's killed.
const ASKED_FOR: Duration = Duration::from_millis(500);

/// How long ending the bridges may take in all.
const ENDED_WITHIN: Duration = Duration::from_secs(2);

/// Run `reading` until it ends, or until `asker` closes (whoever asked gave
/// up on it, or died), then end every bridge it started. How it ended.
///
/// # Errors
///
/// This process can't take in what the reading loses, or the reading
/// didn't start.
pub fn overseen(reading: &mut Command, asker: impl Read + Send + 'static) -> io::Result<ExitStatus> {
    // A second writer can keep stdin open after Session dies. Use the
    // launcher's pid even if we were reparented before we started.
    let parent = std::env::var("FTS_SANDBOX_PARENT")
        .ok()
        .map(|pid| pid.parse::<i32>().map_err(io::Error::other))
        .transpose()?;
    set_child_subreaper(Some(getpid()))?;
    let mut child = reading.spawn()?;
    let given_up = closed(asker);
    let ended = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        let orphaned = parent.is_some_and(|pid| getppid().is_none_or(|now| now.as_raw_nonzero().get() != pid));
        if orphaned || given_up.recv_timeout(LOOK_EVERY) != Err(RecvTimeoutError::Timeout) {
            // Already gone is what was wanted.
            let _ = child.kill();
            break child.wait()?;
        }
    };
    end_bridges();
    Ok(ended)
}

/// Hears when `asker` closes.
fn closed(mut asker: impl Read + Send + 'static) -> mpsc::Receiver<()> {
    let (told, heard) = mpsc::channel();
    std::thread::spawn(move || {
        // Nothing is ever said on it: however the copy ends, it's closed.
        let _ = io::copy(&mut asker, &mut io::sink());
        let _ = told.send(());
    });
    heard
}

/// End every bridge under this process: asked first, then killed.
fn end_bridges() {
    let began = Instant::now();
    while began.elapsed() < ENDED_WITHIN {
        let bridges = bridges_under(getpid());
        if bridges.is_empty() {
            return;
        }
        let signal = if began.elapsed() < ASKED_FOR { Signal::TERM } else { Signal::KILL };
        for bridge in bridges {
            // Gone since it was listed is what was wanted.
            let _ = kill_process(bridge, signal);
        }
        std::thread::sleep(LOOK_EVERY);
    }
}

/// The running bridges among the processes under `top`.
fn bridges_under(top: Pid) -> Vec<Pid> {
    let running = running();
    let mut under = vec![top.as_raw_nonzero().get()];
    let mut looked = 0;
    while let Some(&parent) = under.get(looked) {
        under.extend(running.iter().filter(|(_, of)| **of == parent).map(|(pid, _)| *pid));
        looked += 1;
    }
    under
        .into_iter()
        .skip(1)
        .filter(|pid| is_bridge(*pid))
        .filter_map(Pid::from_raw)
        .collect()
}

/// Every running process, and its parent.
fn running() -> BTreeMap<i32, i32> {
    let processes = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    processes
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            Some((pid, parent_in(&std::fs::read_to_string(entry.path().join("stat")).ok()?)?))
        })
        .collect()
}

/// The parent a `/proc/<pid>/stat` names; `None` for a process that has
/// ended and only waits to be collected. The name before it is in
/// brackets, and may hold anything.
fn parent_in(stat: &str) -> Option<i32> {
    let (_, after_name) = stat.rsplit_once(')')?;
    let mut fields = after_name.split_whitespace();
    (fields.next()? != "Z").then(|| fields.next()?.parse().ok())?
}

fn is_bridge(pid: i32) -> bool {
    std::fs::read(format!("/proc/{pid}/cmdline")).is_ok_and(|line| names_a_bridge(&line))
}

/// Whether a `/proc/<pid>/cmdline` is one plug-in's bridge: some word of
/// it before the plug-in is the bridge's program (Wine's loader or a shell
/// may come first), and it isn't a group's.
fn names_a_bridge(line: &[u8]) -> bool {
    let words: Vec<&str> = line
        .split(|byte| *byte == 0)
        .take(3)
        .filter_map(|word| std::str::from_utf8(word).ok())
        .collect();
    let bridge = words.iter().position(|word| {
        let name = Path::new(word).file_name().and_then(|name| name.to_str());
        name.is_some_and(|name| name.starts_with("yabridge-host"))
    });
    bridge.is_some_and(|at| words.get(at + 1) != Some(&"group"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_process_names_its_parent_whatever_its_own_name_holds() {
        assert_eq!(parent_in("12 (cat) S 7 12 12 0"), Some(7));
        assert_eq!(parent_in("12 (a) Z 9) S 7 12 12 0"), Some(7), "a name with brackets");
        assert_eq!(parent_in("12 (cat) Z 7 12 12 0"), None, "ended");
        assert_eq!(parent_in(""), None);
    }

    #[test]
    fn only_one_plug_ins_bridge_is_a_bridge() {
        assert!(names_a_bridge(b"/usr/bin/yabridge-host.exe.so\0VST3\0/v/X.vst3\0"));
        assert!(names_a_bridge(b"/bin/sh\0/usr/bin/yabridge-host.exe\0VST3\0"), "started by a shell");
        assert!(
            !names_a_bridge(b"/usr/bin/yabridge-host.exe.so\0group\0/run/socket\0"),
            "a group's: other plug-ins use it"
        );
        assert!(!names_a_bridge(b"/usr/bin/wineserver\0"));
        assert!(!names_a_bridge(b"C:\\windows\\system32\\services.exe\0"));
        assert!(!names_a_bridge(b"grep\0-r\0-n\0yabridge-host\0"));
    }

    /// A folder with a program named as the bridge's in it, and a shell
    /// script's text that starts it as yabridge does (its starter gone, so
    /// it's nobody's child) and one other program, each saying its process.
    fn bridging(name: &str) -> (std::path::PathBuf, String) {
        let folder = std::env::temp_dir().join(format!("plugin-scan-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let host = folder.join("yabridge-host.exe");
        std::fs::write(&host, "#!/bin/sh\necho $$ > \"$1\"\nwhile :; do sleep 0.05; done\n").unwrap();
        std::fs::set_permissions(&host, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        let (bridge, service) = (folder.join("bridge"), folder.join("service"));
        let script = format!(
            "(setsid '{}' '{}' >/dev/null 2>&1 &); (setsid sh -c 'echo $$ > \"{}\"; sleep 20' >/dev/null 2>&1 &); while ! [ -s '{}' ] || ! [ -s '{}' ]; do sleep 0.02; done",
            host.display(),
            bridge.display(),
            service.display(),
            bridge.display(),
            service.display()
        );
        (folder, script)
    }

    fn runs(folder: &Path, name: &str) -> bool {
        let pid = std::fs::read_to_string(folder.join(name)).unwrap();
        std::fs::read_to_string(format!("/proc/{}/stat", pid.trim())).is_ok_and(|stat| parent_in(&stat).is_some())
    }

    /// Both ways a reading is over: it ends by itself, or whoever asked for
    /// it closes (gave up, or died). One test, as this process takes in the
    /// orphans of both.
    #[test]
    fn a_readings_bridge_ends_with_it_and_other_programs_are_left() {
        let (folder, script) = bridging("ended");
        let (asker, _held) = io::pipe().unwrap();
        assert!(overseen(Command::new("sh").args(["-c", &script]), asker).unwrap().success());
        assert!(!runs(&folder, "bridge"), "the bridge ended");
        assert!(runs(&folder, "service"), "what isn't a bridge is left alone");

        let (folder, script) = bridging("given-up");
        let (asker, held) = io::pipe().unwrap();
        let seen = folder.join("service");
        let giving_up = std::thread::spawn(move || {
            while std::fs::metadata(&seen).map_or(0, |file| file.len()) == 0 {
                std::thread::sleep(LOOK_EVERY);
            }
            drop(held);
        });
        let ended = overseen(Command::new("sh").args(["-c", &format!("{script}; sleep 20")]), asker).unwrap();
        giving_up.join().unwrap();
        assert!(!ended.success(), "the reading was ended");
        assert!(!runs(&folder, "bridge"), "and its bridge");
    }
}
