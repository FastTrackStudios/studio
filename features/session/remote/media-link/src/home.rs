//! Home's end: the open song's recordings, to a device that may edit it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, SystemTime},
};

use iroh::{
    EndpointId,
    endpoint::{Connection, SendStream},
};
use media::MediaId;
use media_transfer::{Ask, Hash, Hashing, MOST_ASKED, Offered, Whole};
use n0_future::{task, time};

use crate::{DONE, NOT_LET_IN, PIECE, wire};

/// The song that's open.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Song {
    pub folder: PathBuf,
    /// What its items play, as they name it.
    pub plays: BTreeSet<MediaId>,
}

/// Says which song is open just now.
pub type Shelf = Arc<dyn Fn() -> Option<Song> + Send + Sync>;

impl Song {
    /// `media`'s file or its small copy. Only what the song plays, and only
    /// from its own folder: whoever may edit the song can have an item name
    /// any path there is.
    #[must_use]
    pub fn file(&self, media: &MediaId, small: bool) -> Option<PathBuf> {
        if !self.plays.contains(media) {
            return None;
        }
        let file = match small {
            false => self.folder.join(&media.0),
            true => self.folder.join(media_streaming::proxy_path(&media.0)?),
        };
        // Where it really is, links followed. What's hidden is Session's own.
        let (file, folder) = (file.canonicalize().ok()?, self.folder.canonicalize().ok()?);
        let inside = file.strip_prefix(folder).ok()?;
        let hidden = inside.iter().any(|part| part.as_encoded_bytes().starts_with(b"."));
        (!hidden && file.is_file()).then_some(file)
    }
}

/// Whether the device with this key may have them.
pub type May = Arc<dyn Fn(EndpointId) -> bool + Send + Sync>;
/// The most bytes a second for it just now, so that the sound and the edits on
/// the same line aren't held up: none for as fast as it goes.
pub type AtMost = Arc<dyn Fn(EndpointId) -> Option<u64> + Send + Sync>;

/// How many times a second a file that's held back goes on, and the least that
/// goes at once.
const TIMES: u64 = 20;
const LEAST_PIECE: u64 = 1_024;

/// How long the other end has to say what it asks.
const PATIENCE: Duration = Duration::from_secs(10);

/// Gives them to every device. Clone it to share it.
#[derive(Clone)]
pub struct Home {
    shelf: Shelf,
    may: May,
    at_most: AtMost,
    known: Arc<Mutex<BTreeMap<PathBuf, Known>>>,
}

/// A file that was read whole, and as it was then.
#[derive(Clone, Copy, PartialEq)]
struct Known {
    whole: Whole,
    changed: Option<SystemTime>,
}

impl Home {
    #[must_use]
    pub fn new(shelf: Shelf, may: May, at_most: AtMost) -> Home {
        Home {
            shelf,
            may,
            at_most,
            known: Arc::default(),
        }
    }

    fn known(&self) -> MutexGuard<'_, BTreeMap<PathBuf, Known>> {
        self.known.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// See to `connection`, which asked for [`crate::MEDIA`], until it ends.
    /// False when the device isn't let in.
    pub async fn answer(&self, connection: Connection) -> bool {
        let who = connection.remote_id();
        if !(self.may)(who) {
            connection.close(NOT_LET_IN.into(), b"not let in");
            return false;
        }
        while let Ok((mut sending, mut receiving)) = connection.accept_bi().await {
            let home = self.clone();
            task::spawn(async move {
                let ask = time::timeout(PATIENCE, wire::read::<Ask>(&mut receiving)).await;
                // The rights may have been taken back since.
                let may = (home.may)(who);
                match ask {
                    Ok(Some(Ask::About(media))) if may => {
                        let offered = tokio::task::spawn_blocking(move || home.offers(media)).await;
                        if let Ok(offered) = offered {
                            wire::write(&mut sending, &offered).await;
                        }
                    }
                    Ok(Some(Ask::Send { hash, from })) if may => home.send(who, &mut sending, hash, from).await,
                    _ => return,
                }
                // It's gone already when this isn't: nothing more to say.
                let _ = sending.finish();
            });
        }
        connection.close(DONE.into(), b"");
        true
    }

    fn offers(&self, mut media: Vec<MediaId>) -> Vec<Offered> {
        media.truncate(MOST_ASKED);
        let song = (self.shelf)().unwrap_or_default();
        let look = |media: &MediaId, small: bool| self.look(&song.file(media, small)?);
        let offer = |media: MediaId| Offered {
            whole: look(&media, false),
            small: look(&media, true),
            media,
        };
        media.into_iter().map(offer).collect()
    }

    /// What `file` is, read again only when it has changed since.
    fn look(&self, file: &Path) -> Option<Whole> {
        let known = self.known().get(file).copied();
        if let Some(known) = known.filter(|known| stands(file) == Some((known.whole.size, known.changed))) {
            return Some(known.whole);
        }
        let (size, changed) = stands(file)?;
        let whole = Whole {
            hash: hash_of(file).ok()?,
            size,
        };
        // Still being written: a take has no hash until it's over.
        if stands(file) != Some((size, changed)) {
            return None;
        }
        self.known().insert(file.to_owned(), Known { whole, changed });
        Some(whole)
    }

    /// The file whose hash that is, if it was offered and is as it was, and
    /// the open song still plays it.
    fn file_of(&self, hash: Hash) -> Option<(PathBuf, Whole)> {
        let song = (self.shelf)()?;
        let (file, whole) = self
            .known()
            .iter()
            .find(|(file, known)| known.whole.hash == hash && stands(file) == Some((known.whole.size, known.changed)))
            .map(|(file, known)| (file.clone(), known.whole))?;
        let is_it = |media: &MediaId, small| song.file(media, small).is_some_and(|its| its == file);
        let plays = song.plays.iter().any(|media| is_it(media, false) || is_it(media, true));
        plays.then_some((file, whole))
    }

    async fn send(&self, who: EndpointId, sending: &mut SendStream, hash: Hash, from: u64) {
        let Some((file, whole)) = self.file_of(hash) else { return };
        let opened = File::open(file).and_then(|mut file| file.seek(SeekFrom::Start(from)).map(|_| file));
        let Ok(mut file) = opened else { return };
        let mut left = whole.size.saturating_sub(from);
        let mut piece = vec![0; PIECE];
        while left > 0 {
            let began = time::Instant::now();
            let most = (self.at_most)(who).map(|most| most.max(1));
            // Little and often: a whole piece at once would itself hold up a
            // slow line for as long as it takes to go.
            let at_once = most.map_or(PIECE, |most| (most / TIMES).clamp(LEAST_PIECE, PIECE as u64) as usize);
            let some = usize::try_from(left).unwrap_or(at_once).min(at_once);
            // Read whole or not at all: a file cut short meanwhile ends here,
            // and the other end asks again.
            if file.read_exact(&mut piece[..some]).is_err() || sending.write_all(&piece[..some]).await.is_err() {
                return;
            }
            left -= some as u64;
            if let Some(most) = most {
                time::sleep_until(began + Duration::from_secs_f64(some as f64 / most as f64)).await;
            }
        }
    }
}

/// How long `file` is and when it was last changed.
fn stands(file: &Path) -> Option<(u64, Option<SystemTime>)> {
    let found = std::fs::metadata(file).ok().filter(std::fs::Metadata::is_file)?;
    Some((found.len(), found.modified().ok()))
}

/// Read once, a mebibyte at a time.
pub(crate) fn hash_of(file: &Path) -> std::io::Result<Hash> {
    let mut hashing = Hashing::default();
    read_into(file, &mut hashing)?;
    Ok(hashing.done())
}

pub(crate) fn read_into(file: &Path, hashing: &mut Hashing) -> std::io::Result<u64> {
    let mut file = File::open(file)?;
    let mut bytes = vec![0; 16 * PIECE];
    let mut read = 0;
    loop {
        let some = file.read(&mut bytes)?;
        if some == 0 {
            return Ok(read);
        }
        hashing.take(&bytes[..some]);
        read += some as u64;
    }
}
