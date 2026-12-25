//! The recordings of the account's songs, on this device: each file an open
//! song plays is brought from Drive, a piece at a time, into a folder laid
//! out as the account's files are, where the engine streams it from as it does
//! any song's. What is there already is played with no network. A file cut
//! short goes on from where it stopped.

use std::cell::RefCell;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use drive_access::{ByteRange, DocPath, DriveAccess, DriveError};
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

/// How long until those Drive wouldn't give are asked for again: a song's
/// session can be there before its recordings are.
const LOOK_AGAIN_MS: u32 = 60_000;

/// What a song needs brought, and who is told.
pub struct Wanted {
    /// Each file's path in the account ([`media_id`]), once.
    pub files: Vec<String>,
    /// Whether this asking still stands: false for good once another has begun.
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
    /// Files still to come.
    pub left: usize,
    /// Drive can't be reached: it's asked again soon.
    pub waits: bool,
    /// Names of those that can't be had now, and why the last one can't.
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

/// Where a file of the account is kept: a folder by its path there, each
/// version of it a file by its hash. A version replaced is another file, so
/// one that plays is never written over.
struct Kept(PathBuf);

impl Kept {
    fn new(into: &Path, path: &DocPath) -> Kept {
        Kept(into.join(path.as_str()))
    }

    fn version(&self, hash: &str, ends: &str) -> PathBuf {
        let short: String = hash.chars().filter(char::is_ascii_alphanumeric).take(32).collect();
        self.0.join(format!("{short}.{ends}"))
    }

    /// The version `hash`, by the ending the file has: what it's read by.
    fn whole(&self, hash: &str) -> PathBuf {
        let ends = self.0.extension().unwrap_or_default().to_string_lossy();
        self.version(hash, &ends)
    }

    /// Names the version that is played.
    fn played(&self) -> PathBuf {
        self.0.join("played")
    }

    /// The version played, if one is here.
    fn here(&self) -> Option<PathBuf> {
        let hash = std::fs::read_to_string(self.played()).ok()?;
        Some(self.whole(&hash)).filter(|file| file.is_file())
    }

    /// Every version but the one played taken away.
    fn forget_others(&self) {
        let (here, played) = (self.here(), self.played());
        for file in std::fs::read_dir(&self.0).into_iter().flatten().flatten().map(|file| file.path()) {
            if file != played && Some(&file) != here.as_ref() {
                let _ = std::fs::remove_file(file); // it's only room
            }
        }
    }
}

/// Where the file `named` ([`media_id`]) is played from under `into`; none:
/// it isn't here yet.
#[must_use]
pub fn here(into: &Path, named: &str) -> Option<PathBuf> {
    Kept::new(into, &DocPath::new(named)?).here()
}

enum Failed {
    /// Asked again soon.
    Unreached,
    /// It can't be had now, and why.
    Refused(String),
    /// This asking stands no more.
    Left,
}

impl From<DriveError> for Failed {
    fn from(why: DriveError) -> Failed {
        match why {
            // The sign-in is made good, or the song closed with its account.
            DriveError::Unreachable { .. } | DriveError::SignedOut => Failed::Unreached,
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

/// Every file `wanted` names here under `into`, as Drive has it now. Those
/// that can't be had are told, and asked for again until this asking stands
/// no more.
pub async fn bring<D: DriveAccess>(account: &Account<D>, into: &Path, wanted: &Wanted) {
    // How far each file is: bytes here, of how many. Only those that had to come.
    let far = RefCell::new(vec![(0_u64, 0_u64); wanted.files.len()]);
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
    let mut left: Vec<usize> = (0..wanted.files.len()).collect();
    loop {
        let (say, far, coming) = (&say, &far, &coming);
        let each = left.iter().map(|&which| async move {
            let named = &wanted.files[which];
            let gone_on = |here: u64, all: u64| {
                far.borrow_mut()[which] = (here, all);
                say(false, false);
                (wanted.still)()
            };
            let done = bring_one(account, into, named, &gone_on).await;
            let mut came = false;
            {
                let mut now = coming.borrow_mut();
                let name = named.rsplit('/').next().unwrap_or(named);
                let refused = now.refused.iter().position(|had| had == name);
                match &done {
                    Ok(_) if refused.is_some() => drop(now.refused.remove(refused.unwrap_or_default())),
                    Ok(_) => now.left -= 1,
                    Err(Failed::Refused(why)) => {
                        now.why.clone_from(why);
                        if refused.is_none() {
                            tracing::warn!(keyflow.recording = %named, %why, "keyflow: a recording can't be brought");
                            now.refused.push(name.to_owned());
                            now.left -= 1;
                        }
                    }
                    Err(Failed::Unreached | Failed::Left) => {}
                }
                if let Ok(had_to) = done {
                    came = had_to;
                }
            }
            let unreached = matches!(done, Err(Failed::Unreached));
            say(unreached, came);
            done.is_err().then_some((which, unreached))
        });
        let again: Vec<(usize, bool)> = futures_util::stream::iter(each)
            .buffer_unordered(AT_ONCE)
            .filter_map(std::future::ready)
            .collect()
            .await;
        if again.is_empty() || !(wanted.still)() {
            return;
        }
        let soon = again.iter().any(|(_, unreached)| *unreached);
        left = again.into_iter().map(|(which, _)| which).collect();
        web_page::sleep(if soon { REACH_AGAIN_MS } else { LOOK_AGAIN_MS }).await;
        if !(wanted.still)() {
            return;
        }
    }
}

/// The file `named` here; whether it had to come. `gone_on` is told how much
/// of it is here, of how much, and answers whether it's still wanted: asked
/// after each wait, before anything is written, since another asking may be
/// bringing the same file by then.
async fn bring_one<D: DriveAccess>(
    account: &Account<D>,
    into: &Path,
    named: &str,
    gone_on: &dyn Fn(u64, u64) -> bool,
) -> Result<bool, Failed> {
    let path = DocPath::new(named).ok_or_else(|| Failed::Refused("it isn't in your account".to_owned()))?;
    let kept = Kept::new(into, &path);
    let mut entry = match account.listed(&path).await {
        Ok(entry) => entry,
        // With no network, what is here is what there is.
        Err(DriveError::Unreachable { .. }) if kept.here().is_some() => return Ok(false),
        Err(why) => return Err(why.into()),
    };
    for _ in 0..VERSIONS {
        let hash = entry.hash.clone().unwrap_or_default();
        let whole = kept.whole(&hash);
        if kept.here().as_ref() == Some(&whole) {
            kept.forget_others();
            return Ok(false);
        }
        if !gone_on(0, entry.size) {
            return Err(Failed::Left);
        }
        std::fs::create_dir_all(&kept.0)?;
        let part = kept.version(&hash, "part");
        pieces(account, &path, entry.size, &part, gone_on).await?;
        // Changed while it came, its pieces may be of two versions: the new
        // one is brought instead. Only Drive itself can say, not a listing kept.
        let stood_in = account.stood_in();
        let now = account.listed(&path).await?;
        if account.stood_in() != stood_in {
            return Err(Failed::Unreached);
        }
        if !gone_on(entry.size, entry.size) {
            return Err(Failed::Left);
        }
        if now.hash == entry.hash && std::fs::metadata(&part)?.len() == entry.size {
            std::fs::rename(&part, &whole)?;
            std::fs::write(kept.played(), &hash)?;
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
        let end = size.min(at + PIECE);
        let piece = account.range(path, ByteRange { start: at, end }).await?;
        if !gone_on(at, size) {
            return Err(Failed::Left);
        }
        if piece.is_empty() {
            // Shorter than it was listed: another version of it by now.
            break;
        }
        to.write_all(&piece)?;
        at += piece.len() as u64;
    }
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
            std::fs::read(here(self.into.path(), path)?).ok()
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
        // Until all that can come has.
        let said = bench.bring(&["Studio/Songs/Tide/gone.wav", CLICK], |coming| coming.left > 0);
        assert_eq!(said.as_deref(), Some("gone.wav isn't heard: it isn't in your account"));
        assert_eq!(bench.here(CLICK), Some(sound(7, 10)));
    }

    #[test]
    fn a_version_that_plays_stays_until_the_song_is_opened_again() {
        let bench = Bench::new();
        bench.put(TIDE, &sound(8, 100));
        bench.bring(&[TIDE], |_| true);
        let plays = here(bench.into.path(), TIDE).expect("here");
        assert_eq!(plays.extension().and_then(|ends| ends.to_str()), Some("wav"), "read by its ending");
        bench.put(TIDE, &sound(9, 100));
        bench.bring(&[TIDE], |_| true);
        assert_eq!(std::fs::read(&plays).ok(), Some(sound(8, 100)), "never written over");
        assert_ne!(here(bench.into.path(), TIDE), Some(plays.clone()), "the new one is another file");
        bench.bring(&[TIDE], |_| true);
        assert!(!plays.exists());
        assert_eq!(bench.here(TIDE), Some(sound(9, 100)));
    }

    #[test]
    fn an_asking_that_another_took_over_from_writes_no_more() {
        let bench = Bench::new();
        let drums = sound(10, 2 * PIECE);
        bench.put(TIDE, &drums);
        // The other begins, and ends, while a piece of the first's is on its way.
        let stands = Rc::new(std::cell::Cell::new(true));
        let still = stands.clone();
        let first = Wanted {
            files: vec![TIDE.to_owned()],
            still: Rc::new(move || still.get()),
            tell: Rc::new(|_, _| {}),
        };
        let mut late = Box::pin(async {
            let gone_on = |here: u64, _| {
                if here == PIECE {
                    stands.set(false);
                }
                (first.still)()
            };
            bring_one(&bench.account, bench.into.path(), TIDE, &gone_on).await
        });
        assert!(matches!(pollster::block_on(&mut late), Err(Failed::Left)));
        let (kept, hash) = (
            Kept::new(bench.into.path(), &DocPath::new(TIDE).expect("a path")),
            drive_access_fake::hash_of(&drums),
        );
        assert_eq!(std::fs::metadata(kept.version(&hash, "part")).expect("a part").len(), PIECE);
        bench.bring(&[TIDE], |_| true);
        assert_eq!(bench.here(TIDE), Some(drums));
    }
}
