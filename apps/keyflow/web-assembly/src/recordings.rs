//! The recordings of the account's songs, on this device: each file an open
//! song plays is brought from Drive, a piece at a time, into a folder laid
//! out as the account's files are, where the engine streams it from as it does
//! any song's. What is there already is played with no network. A file cut
//! short goes on from where it stopped.

use std::cell::RefCell;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use drive_access::{ByteRange, DocPath, DriveAccess, DriveError, Entry};
use futures_util::StreamExt as _;
use keyflow_drive::Account;

pub use crate::playback::media_id;

/// How much of a file is asked for at a time: all that is in memory of it.
pub const PIECE: u64 = 4 << 20;
/// Files brought at once.
const AT_ONCE: usize = 3;
/// Versions of a file begun before it's let be: it changes as fast as it comes.
const VERSIONS: usize = 5;
/// How long until Drive is asked again when it can't be reached.
const REACH_AGAIN_MS: u32 = 10_000;

/// What a song needs brought, and who is told.
pub struct Wanted {
    /// Each file's path in the account ([`media_id`]).
    pub files: Vec<String>,
    /// Whether they're still wanted: another song may be open by now.
    pub still: Rc<dyn Fn() -> bool>,
    /// How it goes, and whether a file has just come.
    pub tell: Rc<dyn Fn(&Coming, bool)>,
}

/// How far a song's recordings are.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Coming {
    /// Bytes here, of how many.
    pub here: u64,
    pub all: u64,
    /// Files not here yet.
    pub left: usize,
    /// Drive can't be reached: it's asked again soon.
    pub waits: bool,
    /// Names of those that can't be had, and why the last one can't.
    pub refused: Vec<String>,
    pub why: String,
}

impl Coming {
    /// Said while the song plays without some of them; none: all are here.
    #[must_use]
    pub fn words(&self) -> Option<String> {
        const MB: u64 = 1 << 20;
        let mb = |bytes: u64| bytes.div_ceil(MB);
        match (self.left, self.refused.as_slice()) {
            (0, []) => None,
            (0, [one]) => Some(format!("{one} isn't heard: {}", self.why)),
            (0, some) => Some(format!("{} recordings aren't heard: {}", some.len(), self.why)),
            _ if self.waits => Some("The recordings wait for a connection".to_owned()),
            _ if self.all == 0 => Some("The recordings are coming".to_owned()),
            _ => Some(format!("The recordings are coming: {} of {} MB", mb(self.here), mb(self.all))),
        }
    }
}

/// Where the file at `path` in the account is, under `into`.
#[must_use]
pub fn place(into: &Path, path: &DocPath) -> PathBuf {
    into.join(path.as_str())
}

/// Beside `file`, hidden: which version of it this is.
fn stamp(file: &Path) -> PathBuf {
    beside(file, "version")
}

/// Beside `file`, hidden: as much of the version `hash` as has come.
fn part(file: &Path, hash: &str) -> PathBuf {
    let short: String = hash.chars().filter(char::is_ascii_alphanumeric).take(16).collect();
    beside(file, &format!("{short}.part"))
}

fn beside(file: &Path, what: &str) -> PathBuf {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    file.with_file_name(format!(".{name}.{what}"))
}

/// Whether `file` is here whole, as `entry` lists it.
fn is_here(file: &Path, entry: &Entry) -> bool {
    let size = std::fs::metadata(file).is_ok_and(|meta| meta.len() == entry.size);
    size && std::fs::read_to_string(stamp(file)).ok() == entry.hash
}

enum Failed {
    /// Asked again soon.
    Unreached,
    /// It can't be had, and why.
    Refused(String),
    /// Nobody wants it any more.
    Left,
}

impl From<DriveError> for Failed {
    fn from(why: DriveError) -> Failed {
        match why {
            DriveError::Unreachable { .. } => Failed::Unreached,
            DriveError::NotFound { .. } => Failed::Refused("it isn't in your account".to_owned()),
            why => Failed::Refused(why.to_string()),
        }
    }
}

impl From<std::io::Error> for Failed {
    fn from(why: std::io::Error) -> Failed {
        Failed::Refused(match why.kind() {
            std::io::ErrorKind::StorageFull => "there is no room for it on this device".to_owned(),
            _ => format!("it can't be kept here: {why}"),
        })
    }
}

/// How far each file is: bytes here, of how many. Only those that had to come.
type Far = RefCell<Vec<(u64, u64)>>;

/// Every file `wanted` names here under `into`, as Drive has it now; those
/// that can't be had are told. Waits out a lost connection, until nobody
/// wants them.
pub async fn bring<D: DriveAccess>(account: &Account<D>, into: &Path, wanted: &Wanted) {
    let far: Far = RefCell::new(vec![(0, 0); wanted.files.len()]);
    let coming = RefCell::new(Coming {
        left: wanted.files.len(),
        ..Coming::default()
    });
    let say = |waits: bool, came: bool| {
        if !(wanted.still)() {
            return;
        }
        let now = {
            let mut coming = coming.borrow_mut();
            coming.here = far.borrow().iter().map(|(here, _)| here).sum();
            coming.all = far.borrow().iter().map(|(_, all)| all).sum();
            coming.waits = waits;
            coming.clone()
        };
        (wanted.tell)(&now, came);
    };
    say(false, false);
    let (say, far, coming) = (&say, &far, &coming);
    let each = wanted.files.iter().enumerate().map(|(which, named)| async move {
        let gone_on = |here: u64, all: u64| {
            far.borrow_mut()[which] = (here, all);
            say(false, false);
            (wanted.still)()
        };
        let done = loop {
            match bring_one(account, into, named, &gone_on).await {
                Err(Failed::Unreached) if (wanted.still)() => {
                    say(true, false);
                    web_page::sleep(REACH_AGAIN_MS).await;
                }
                done => break done,
            }
        };
        let mut came = false;
        match done {
            Ok(had_to) => came = had_to,
            Err(Failed::Refused(why)) => {
                tracing::warn!(keyflow.recording = %named, %why, "keyflow: a recording can't be brought");
                let mut now = coming.borrow_mut();
                now.refused.push(named.rsplit('/').next().unwrap_or(named).to_owned());
                now.why = why;
            }
            Err(Failed::Unreached | Failed::Left) => return,
        }
        coming.borrow_mut().left -= 1;
        say(false, came);
    });
    futures_util::stream::iter(each)
        .buffer_unordered(AT_ONCE)
        .collect::<Vec<()>>()
        .await;
}

/// The file `named` here; whether it had to come. `gone_on` is told how much
/// of it is here, of how much, and answers whether it's still wanted.
async fn bring_one<D: DriveAccess>(
    account: &Account<D>,
    into: &Path,
    named: &str,
    gone_on: &dyn Fn(u64, u64) -> bool,
) -> Result<bool, Failed> {
    let path = DocPath::new(named).ok_or_else(|| Failed::Refused("it isn't in your account".to_owned()))?;
    let file = place(into, &path);
    let mut entry = match account.listed(&path).await {
        Ok(entry) => entry,
        // With no network, what is here is what there is.
        Err(DriveError::Unreachable { .. }) if file.is_file() && stamp(&file).is_file() => return Ok(false),
        Err(why) => return Err(why.into()),
    };
    if is_here(&file, &entry) {
        return Ok(false);
    }
    std::fs::create_dir_all(file.parent().unwrap_or(into))?;
    for _ in 0..VERSIONS {
        let part = part(&file, entry.hash.as_deref().unwrap_or_default());
        pieces(account, &path, entry.size, &part, gone_on).await?;
        // Changed while it came, its pieces may be of two versions: the new
        // one is brought instead.
        let now = account.listed(&path).await?;
        if now.hash == entry.hash && std::fs::metadata(&part)?.len() == entry.size {
            // Without its version between the two: cut short here, it comes again.
            let _ = std::fs::remove_file(stamp(&file)); // none there is fine
            std::fs::rename(&part, &file)?;
            std::fs::write(stamp(&file), entry.hash.as_deref().unwrap_or_default())?;
            return Ok(true);
        }
        std::fs::remove_file(&part)?;
        entry = now;
    }
    Err(Failed::Refused("it keeps changing in your account".to_owned()))
}

/// The file at `path`, `size` bytes of it, added to what `part` has of it already.
async fn pieces<D: DriveAccess>(
    account: &Account<D>,
    path: &DocPath,
    size: u64,
    part: &Path,
    gone_on: &dyn Fn(u64, u64) -> bool,
) -> Result<(), Failed> {
    let mut to = std::fs::OpenOptions::new().create(true).append(true).open(part)?;
    let mut at = to.metadata()?.len();
    while at < size {
        if !gone_on(at, size) {
            return Err(Failed::Left);
        }
        let end = size.min(at + PIECE);
        let piece = account.range(path, ByteRange { start: at, end }).await?;
        if piece.is_empty() {
            // Shorter than it was listed: another version of it by now.
            break;
        }
        to.write_all(&piece)?;
        at += piece.len() as u64;
    }
    gone_on(at, size);
    Ok(())
}

#[cfg(test)]
mod tests {
    use drive_access::OrgId;
    use drive_access_fake::{FakeDrive, Network};

    use super::*;

    const TIDE: &str = "Studio/Songs/Tide/Media/drums.wav";
    const CLICK: &str = "Studio/Shared/click.wav";

    struct Bench {
        drive: FakeDrive,
        org: OrgId,
        account: Account<FakeDrive>,
        into: tempfile::TempDir,
        told: Rc<RefCell<Vec<(Coming, bool)>>>,
    }

    impl Bench {
        fn new() -> Bench {
            let drive = FakeDrive::new();
            let org = OrgId("home".into());
            drive.add_org(org.clone());
            drive.sign_in_as("someone");
            Bench {
                account: Account::new(drive.clone(), org.clone()),
                drive,
                org,
                into: tempfile::tempdir().expect("a folder"),
                told: Rc::default(),
            }
        }

        fn put(&self, path: &str, bytes: &[u8]) {
            self.drive.put(&self.org, &DocPath::new(path).expect("a path"), bytes);
        }

        fn here(&self, path: &str) -> Option<Vec<u8>> {
            std::fs::read(self.into.path().join(path)).ok()
        }

        /// `files` brought, `each` done at every word of it: it answers
        /// whether they're still wanted. What was told last.
        fn bring(&self, files: &[&str], each: impl Fn(&Coming) -> bool + 'static) -> Option<String> {
            let still = Rc::new(std::cell::Cell::new(true));
            let (told, going) = (self.told.clone(), still.clone());
            self.told.borrow_mut().clear();
            let wanted = Wanted {
                files: files.iter().map(|&file| file.to_owned()).collect(),
                still: Rc::new(move || still.get()),
                tell: Rc::new(move |coming, came| {
                    told.borrow_mut().push((coming.clone(), came));
                    going.set(going.get() && each(coming));
                }),
            };
            pollster::block_on(bring(&self.account, self.into.path(), &wanted));
            self.told.borrow().last().and_then(|(coming, _)| coming.words())
        }

        /// How many files came the last time.
        fn came(&self) -> usize {
            self.told.borrow().iter().filter(|(_, came)| *came).count()
        }
    }

    fn sound(of: u8, bytes: u64) -> Vec<u8> {
        (0..bytes).map(|at| (at % 251) as u8 ^ of).collect()
    }

    #[test]
    fn a_song_s_recordings_come_whole_once_and_are_there_with_no_network() {
        let bench = Bench::new();
        let drums = sound(1, 2 * PIECE + 77);
        bench.put(TIDE, &drums);
        bench.put(CLICK, &sound(2, 500));
        assert_eq!(bench.bring(&[TIDE, CLICK], |_| true), None);
        assert_eq!(bench.here(TIDE), Some(drums.clone()));
        assert_eq!(bench.here(CLICK), Some(sound(2, 500)));
        assert_eq!(bench.came(), 2);
        let words: Vec<String> = bench.told.borrow().iter().filter_map(|(coming, _)| coming.words()).collect();
        assert!(words.contains(&"The recordings are coming: 4 of 9 MB".to_owned()), "{words:?}");

        assert_eq!(bench.bring(&[TIDE, CLICK], |_| true), None);
        assert_eq!(bench.came(), 0, "they were here");
        bench.drive.network(Network::Down);
        assert_eq!(bench.bring(&[TIDE, CLICK], |_| true), None);
        assert_eq!(bench.here(TIDE), Some(drums));
    }

    #[test]
    fn a_file_left_half_way_goes_on_from_there() {
        let bench = Bench::new();
        let drums = sound(3, 3 * PIECE);
        bench.put(TIDE, &drums);
        bench.bring(&[TIDE], |coming| coming.here < 2 * PIECE);
        assert_eq!(bench.here(TIDE), None, "nothing plays half a file");
        bench.bring(&[TIDE], |_| true);
        let first = bench.told.borrow().iter().map(|(coming, _)| coming.here).find(|here| *here > 0);
        assert_eq!(first, Some(2 * PIECE), "what had come isn't asked for again");
        assert_eq!(bench.here(TIDE), Some(drums));
    }

    #[test]
    fn a_file_changed_while_it_comes_is_the_new_one_and_a_later_change_comes_too() {
        let bench = Bench::new();
        bench.put(TIDE, &sound(4, 2 * PIECE));
        let (drive, org) = (bench.drive.clone(), bench.org.clone());
        let newer = sound(5, 2 * PIECE + 9);
        let (bytes, changed) = (newer.clone(), std::cell::Cell::new(false));
        bench.bring(&[TIDE], move |coming| {
            if coming.here == PIECE && !changed.replace(true) {
                drive.put(&org, &DocPath::new(TIDE).expect("a path"), bytes.clone());
            }
            true
        });
        assert_eq!(bench.here(TIDE), Some(newer), "never a piece of each");
        // Of the same length, as a take rendered again is.
        bench.put(TIDE, &sound(6, 2 * PIECE + 9));
        bench.bring(&[TIDE], |_| true);
        assert_eq!(bench.here(TIDE), Some(sound(6, 2 * PIECE + 9)));
    }

    #[test]
    fn one_that_isn_t_in_the_account_is_said_and_the_others_come() {
        let bench = Bench::new();
        bench.put(CLICK, &sound(7, 10));
        let said = bench.bring(&["Studio/Songs/Tide/gone.wav", CLICK], |_| true);
        assert_eq!(said.as_deref(), Some("gone.wav isn't heard: it isn't in your account"));
        assert_eq!(bench.here(CLICK), Some(sound(7, 10)));
    }
}
