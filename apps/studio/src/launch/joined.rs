//! An app that joined another's song by its folder, once that app is gone:
//! what it does then, on a thread of its own.
//!
//! - The host goes just after it was joined: it was closing already, and the
//!   song is this one's then ([`start_again`]).
//! - It goes later: the song is closed there, and this one stays, to open it
//!   here or join it again ([`crate::closed_there`]), either by starting over.
//! - The host went to a song in no folder known here (a setlist's), or was
//!   joined by an invite: it's over, and the window closes.

use std::{
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

use carrier::Invite;
use studio_engine::Engine;

use super::STARTED;
#[cfg(feature = "window")]
use super::finishing;
use crate::closed_there::{Joined, Song, again_with, in_place};

/// How long after its start a host that goes was closing already then, and
/// nothing has been done in the session yet.
const JUST_STARTED: Duration = Duration::from_secs(8);

/// Says a program has been started again once ([`start_again`]): a host that
/// answers at its door and never lets anyone in would have it go round for
/// ever.
const AGAIN: &str = "STUDIO_STARTED_AGAIN";

/// Says a program has started over to join a song again, which nobody asked
/// it to: with its host gone at once, the song isn't this one's.
const JOINS_AGAIN: &str = "STUDIO_JOINS_AGAIN";

/// The app this one joined.
pub(super) struct Host {
    pub network: studio_assembly::LocalNetwork,
    /// Where it shares its session.
    pub socket: PathBuf,
    /// The song's folder it was joined by; none: by an invite.
    pub folder: Option<PathBuf>,
    /// This program was started on that folder, by name.
    pub named: bool,
    /// Where apps note what they open.
    pub places: launcher_home::Places,
}

/// How a song closed in the other app is open again.
enum Opened {
    /// Asked for here.
    Here,
    /// In the app that shares it at this socket.
    There(PathBuf),
}

/// Stay with `host`'s song on `engine` until it's gone, then as above. What a
/// window of this app says of it by then, if it's one that stays.
///
/// # Errors
/// There's no thread to do it on.
pub(super) fn watch(host: Host, engine: Arc<Engine>, windowed: bool) -> Result<Option<Joined>, String> {
    let (ask, asked) = mpsc::channel();
    let shown = (windowed && host.folder.is_some()).then(|| {
        Joined::new(move || {
            // Its thread is there for as long as the app.
            let _ = ask.send(());
        })
    });
    let joined = shown.clone();
    std::thread::Builder::new()
        .name("host watch".into())
        .spawn(move || {
            let song = host.until_gone(&engine);
            let joins_again = std::env::var_os(JOINS_AGAIN).is_some();
            if host.folder.is_some() && !joins_again && STARTED.get_or_init(Instant::now).elapsed() < JUST_STARTED {
                start_again();
            }
            if let (Some(joined), Some(folder)) = (joined, song) {
                eprintln!("studio: the app that had {} open closed it", folder.display());
                joined.close(&folder);
                host.stay(&joined, &folder, &asked);
            }
            if windowed {
                eprintln!("studio: the host closed the session; closing");
                #[cfg(feature = "window")]
                finishing::end_beside_the_windows();
            }
        })
        .map(|_| shown)
        .map_err(|why| format!("watching the host: {why}"))
}

impl Host {
    /// Wait until it's gone. The folder of the song it had open then, if
    /// that's known.
    fn until_gone(&self, engine: &Engine) -> Option<PathBuf> {
        /// How often it's looked which song it has open.
        const LOOKS: Duration = Duration::from_secs(1);
        let gone = self.network.host_gone();
        let Some(folder) = self.folder.clone() else {
            gone.wait(None);
            return None;
        };
        let mut song = Song::joined(folder, engine.document());
        while !gone.wait(Some(LOOKS)) {
            song.look(engine.document(), launcher_home::unix_ms(), || self.latest());
        }
        // One it went to just now isn't known.
        song.look(engine.document(), launcher_home::unix_ms(), || None);
        song.folder()
    }

    /// The song opened last on this computer and when, if it's this host that
    /// has it open.
    fn latest(&self) -> Option<(PathBuf, i64)> {
        let (folder, at) = self.places.latest()?;
        let has_it = studio_assembly::folder_host(&folder)?.socket == self.socket;
        has_it.then_some((folder, at))
    }

    /// The song in `folder` is closed there: start over once it's `asked` for
    /// here or open there again, and say in `shown` why that couldn't be.
    fn stay(self, shown: &Joined, folder: &Path, asked: &mpsc::Receiver<()>) -> ! {
        let other = (!self.named || self.folder.as_deref() != Some(folder)).then(|| folder.to_path_buf());
        let mut was = self.socket.clone();
        loop {
            let why = match self.until_opened(folder, &was, asked) {
                Opened::Here if !launcher_home::drive::holds_a_song(folder) => {
                    format!("The song isn't in {} any more. Open it from where it is now.", folder.display())
                }
                Opened::Here => start_over(other.clone(), false),
                Opened::There(host) => {
                    // Not tried twice on the same one.
                    was = host;
                    start_over(other.clone(), true)
                }
            };
            eprintln!("studio: {why}");
            shown.refuse(why);
        }
    }

    /// Wait until the song in `folder` is `asked` for here, or is open in
    /// another app again: not the one that closed it, which `was` at this
    /// socket. One that's only opening it is waited for, so that this app's
    /// lights are out for as short as can be.
    fn until_opened(&self, folder: &Path, was: &Path, asked: &mpsc::Receiver<()>) -> Opened {
        /// How often it's looked for.
        const LOOKS: Duration = Duration::from_millis(250);
        /// After as many looks (a minute) it's taken to be open all the same:
        /// an older app never says so.
        const AT_MOST: u32 = 240;
        let mut looked = 0;
        while matches!(asked.recv_timeout(LOOKS), Err(mpsc::RecvTimeoutError::Timeout)) {
            let Some(host) = studio_assembly::folder_host(folder).filter(|host| host.socket != was) else {
                looked = 0;
                continue;
            };
            looked += 1;
            // Its clock is there once the song is open.
            let invite = Invite::socket(&host.socket.to_string_lossy());
            let is_open = || self.network.connect_clock(&invite, crate::show_follow::follower_peer()).is_ok();
            if looked >= AT_MOST || is_open() {
                return Opened::There(host.socket);
            }
        }
        Opened::Here
    }
}

/// This program from its start while its windows are up, on the song it was
/// on (`other`: not the one it was started on), to open it, or to join
/// whoever has it by now (`by_itself`: nobody asked). Comes back only when it
/// can't: why.
fn start_over(other: Option<PathBuf>, by_itself: bool) -> String {
    use std::os::unix::process::CommandExt as _;
    let me = match this_program() {
        Ok(me) => me,
        Err(why) => return why,
    };
    #[cfg(feature = "window")]
    finishing::finish();
    let mut again = Command::new(me);
    again
        .args(again_with(std::env::args_os().skip(1), other))
        .env_remove(AGAIN)
        .env_remove(JOINS_AGAIN);
    if by_itself {
        again.env(JOINS_AGAIN, "1");
    }
    // A Mac app's windows belong to its process: a new one takes over.
    let why = if cfg!(target_os = "macos") {
        match again.spawn() {
            #[cfg(feature = "window")]
            Ok(_) => finishing::end_beside_the_windows(),
            #[cfg(not(feature = "window"))]
            Ok(_) => std::process::exit(0),
            Err(why) => why,
        }
    } else {
        again.exec()
    };
    format!("This app couldn't start again: {why}. Close it and open it anew.")
}

/// This program from its start, in this process, with what it was started
/// with. Comes back only when it can't, or has done so before.
pub(super) fn start_again() {
    use std::os::unix::process::CommandExt as _;
    // An app on a phone can't start itself.
    if cfg!(target_os = "ios") || std::env::var_os(AGAIN).is_some() {
        return;
    }
    eprintln!("studio: the Session that had it open closed just now: starting again");
    let why = this_program().map_or_else(
        |why| why,
        |me| {
            let mut again = Command::new(me);
            again.args(std::env::args_os().skip(1)).env(AGAIN, "1").exec().to_string()
        },
    );
    eprintln!("studio: couldn't start again: {why}");
}

/// This program's file, the new one where an update has replaced it.
fn this_program() -> Result<PathBuf, String> {
    let me = std::env::current_exe().map_err(|why| format!("This app's file isn't found: {why}"))?;
    let me = in_place(me);
    if me.exists() {
        Ok(me)
    } else {
        Err(format!("This app isn't at {} any more. Close it and open it anew.", me.display()))
    }
}
