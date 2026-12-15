//! Keyflow on a desktop, wired: the library from the folders Studio keeps
//! (`setlist-files`), and joining a playing Session over its show link
//! (`lan-carrier` + `follower`), the same link Ignition and Signal follow.
//! No engine: Keyflow reads where Session is and draws the chart there.
//!
//! The Sessions offered on Home with one tap: the one on this computer
//! (when its show-link pass is here) and the last one joined (kept in
//! Keyflow's folder, `last-session`, readable by this user only).

mod library;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use carrier::{CarrierRef, PeerId};
use follower::{Follower, SyncStatus};
use keyflow_pages::KeyflowHost;
use keyflow_pages::model::{Following, JoinCode, Library, Link, Offer, Show};

/// The port Session's show link listens on unless told.
pub const SHOW_PORT: u16 = 47_711;
/// The file the last Session joined is kept in, in Keyflow's folder.
pub const LAST_SESSION: &str = "last-session";

/// Where Keyflow reads and keeps things.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folders {
    /// The songs' and setlists' folders (Studio's).
    pub songs: PathBuf,
    pub setlists: PathBuf,
    /// This computer's Session show-link pass (`<data>/studio/show-link.pass`).
    pub show_pass: Option<PathBuf>,
    /// Keyflow's own folder.
    pub home: PathBuf,
}

/// How a join code becomes a link to its Session: the show link's
/// network carrier on a desktop, an in-memory one in a test.
pub type Dial = Box<dyn Fn(&JoinCode) -> Result<CarrierRef, String>>;
/// What time it is, ms, on the clock the follower keeps.
pub type Clock = Rc<dyn Fn() -> f64>;

/// Keyflow's host on a desktop.
pub struct Desktop {
    folders: Folders,
    dial: Dial,
    clock: Clock,
    joined: RefCell<Option<Joined>>,
}

/// A Session joined: its code, and the follower on its link (or why the
/// link couldn't be opened).
struct Joined {
    code: JoinCode,
    follow: Result<Follower, String>,
}

impl Desktop {
    /// Keyflow over `folders`, joining over the network on this process's clock.
    #[must_use]
    pub fn new(folders: Folders) -> Desktop {
        let started = Instant::now();
        Desktop::with(
            folders,
            Box::new(dial_lan),
            Rc::new(move || started.elapsed().as_secs_f64() * 1_000.0),
        )
    }

    /// Keyflow over `folders`, joining by `dial`, timed by `clock`.
    #[must_use]
    pub fn with(folders: Folders, dial: Dial, clock: Clock) -> Desktop {
        Desktop {
            folders,
            dial,
            clock,
            joined: RefCell::new(None),
        }
    }

    fn now(&self) -> f64 {
        (self.clock)()
    }

    /// The Sessions offered with one tap.
    fn offered(&self) -> Vec<Offer> {
        let here = self.folders.show_pass.as_deref().and_then(read_pass).map(|pass| Offer {
            label: "Session on this computer".to_owned(),
            code: JoinCode {
                address: format!("127.0.0.1:{SHOW_PORT}"),
                pass,
            },
        });
        let last = read_last(&self.folders.home.join(LAST_SESSION)).map(|code| Offer {
            label: "The last Session joined".to_owned(),
            code,
        });
        let mut offered: Vec<Offer> = here.into_iter().collect();
        offered.extend(last.filter(|last| offered.iter().all(|offer| offer.code != last.code)));
        offered
    }
}

impl KeyflowHost for Desktop {
    fn library(&self) -> Library {
        let store = setlist_files::FolderStore::new(setlist_files::Folders {
            songs: self.folders.songs.clone(),
            setlists: self.folders.setlists.clone(),
        });
        library::read(&store, &self.folders.songs)
    }

    fn join(&self, code: &JoinCode) {
        let follow = (self.dial)(code).map(|carrier| Follower::studio(with_port(&code.address), carrier));
        match &follow {
            Ok(_) => {
                tracing::info!(address = %code.address, "keyflow: joining Session");
                if let Err(why) = keep_last(&self.folders.home, code) {
                    tracing::warn!(%why, "keyflow: the Session joined wasn't kept");
                }
            }
            Err(why) => tracing::warn!(%why, address = %code.address, "keyflow: couldn't join Session"),
        }
        *self.joined.borrow_mut() = Some(Joined {
            code: code.clone(),
            follow,
        });
    }

    fn leave(&self) {
        *self.joined.borrow_mut() = None;
    }

    fn following(&self) -> Following {
        let now = self.now();
        let mut joined = self.joined.borrow_mut();
        let (link, show) = match joined.as_mut() {
            None => (Link::Off, None),
            Some(Joined { code, follow: Err(why) }) => (
                Link::Failed {
                    to: code.address.clone(),
                    why: why.clone(),
                },
                None,
            ),
            Some(Joined { code, follow: Ok(follow) }) => {
                follow.poll(now);
                let to = code.address.clone();
                let link = match follow.sync(now, None) {
                    SyncStatus::Waiting { .. } => Link::Joining { to },
                    SyncStatus::Up { .. } => Link::Up { to },
                    SyncStatus::Lost { .. } => Link::Lost { to },
                };
                let show = follow.followed(now).map(|heard| Show {
                    setlist: None,
                    entry: heard.entry,
                    seconds: heard.seconds,
                    playing: heard.playing,
                    section: heard.section,
                });
                (link, show)
            }
        };
        Following {
            link,
            show,
            offered: self.offered(),
        }
    }
}

/// A link to the Session `code` names, over the network (the carrier
/// holds the link open while the follower has it).
fn dial_lan(code: &JoinCode) -> Result<CarrierRef, String> {
    let pass = lan_carrier::Pass::parse(&code.pass).map_err(|why| format!("that pass isn't Session's: {why}"))?;
    let address = with_port(&code.address);
    let link = lan_carrier::Link::open(&address, own_peer(), pass).map_err(|why| format!("{address}: {why}"))?;
    Ok(Arc::new(link))
}

/// This process's own peer on Session's relay, so two Keyflows never share one.
fn own_peer() -> PeerId {
    PeerId(2_000 + u64::from(std::process::id()))
}

/// `host` given Session's port when it names none.
fn with_port(address: &str) -> String {
    let address = address.trim();
    if address.contains(':') {
        address.to_owned()
    } else {
        format!("{address}:{SHOW_PORT}")
    }
}

/// The pass in a pass file, when there is one.
fn read_pass(file: &Path) -> Option<String> {
    std::fs::read_to_string(file)
        .ok()
        .map(|pass| pass.trim().to_owned())
        .filter(|pass| !pass.is_empty())
}

/// The last Session joined, kept as its join code's two words.
fn read_last(file: &Path) -> Option<JoinCode> {
    JoinCode::parse(&std::fs::read_to_string(file).ok()?).ok()
}

/// `code` kept as the last Session joined, readable by this user only.
fn keep_last(home: &Path, code: &JoinCode) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    let file = home.join(LAST_SESSION);
    std::fs::write(&file, format!("{} {}\n", code.address, code.pass))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
