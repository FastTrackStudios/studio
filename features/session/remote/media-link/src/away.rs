//! The other end: what isn't here, fetched into the song's folder.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, OpenOptions},
    io::Write as _,
    path::{Component, Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use iroh::{Endpoint, EndpointAddr, endpoint::Connection};
use media::MediaId;
use media_transfer::{Ask, Hashing, MOST_ASKED, Needed, Offered, Place, Takes, TransferError, Whole, next};
use n0_future::time;
use tokio::sync::watch;

use crate::{DONE, MEDIA, PIECE, home::read_into, wire};

/// How long between one try and the next, at first and at most.
const AT_FIRST: Duration = Duration::from_millis(250);
const AT_MOST: Duration = Duration::from_secs(5);
/// How long a line may bring nothing before another is tried.
const SILENCE: Duration = Duration::from_secs(10);
/// Home reads every file it's asked about whole, the first time.
const LOOKING: Duration = Duration::from_secs(300);

/// What's wanted here, as it stands.
#[derive(Debug, Clone, PartialEq)]
pub struct Wanted {
    /// What isn't here, in the song's order.
    pub needed: Vec<Needed>,
    pub place: Place,
    pub takes: Takes,
}

/// How it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Told {
    /// `have` bytes of it are here.
    Fetching { media: MediaId, have: u64, of: u64 },
    /// It's here, in this file.
    Here { media: MediaId, file: PathBuf },
    /// Home doesn't have it either, or no small copy of it.
    NotThere { media: MediaId },
    /// It won't be tried again on this line.
    Failed { media: MediaId, why: FetchError },
}

pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;
/// Asked before a file that many bytes long is fetched: makes room, or says
/// there's none (`media_transfer::make_room`).
pub type Room = Arc<dyn Fn(u64) -> Result<(), TransferError> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FetchError {
    #[error("that computer can't be reached just now")]
    NotThere,
    /// What came isn't what was asked for. It's thrown away.
    #[error("it came damaged")]
    Damaged,
    #[error("another file is called {0} here")]
    NameTaken(String),
    #[error("it couldn't be written: {0}")]
    Unwritten(String),
    #[error(transparent)]
    Transfer(#[from] TransferError),
}

impl From<std::io::Error> for FetchError {
    fn from(why: std::io::Error) -> FetchError {
        FetchError::Unwritten(why.to_string())
    }
}

/// Where `media` goes in `folder`: its own place when that's inside it, else
/// `Media/<its name>`. None for one without a name.
#[must_use]
pub fn place_of(folder: &Path, media: &MediaId, small: bool) -> Option<PathBuf> {
    let path = Path::new(&media.0);
    let inside = path.components().all(|part| matches!(part, Component::Normal(_)));
    let whole = if inside && path.file_name().is_some() {
        path.to_owned()
    } else {
        Path::new("Media").join(path.file_name()?)
    };
    if !small {
        return Some(folder.join(whole));
    }
    Some(folder.join(media_streaming::proxy_path(whole.to_str()?)?))
}

/// What home says `media` are.
///
/// # Errors
///
/// [`FetchError::NotThere`].
pub async fn about(connection: &Connection, media: &[MediaId]) -> Result<Vec<Offered>, FetchError> {
    let mut offered = Vec::new();
    for some in media.chunks(MOST_ASKED) {
        let answer = async {
            let (mut sending, mut receiving) = connection.open_bi().await.ok()?;
            wire::write(&mut sending, &Ask::About(some.to_vec())).await.then_some(())?;
            wire::read::<Vec<Offered>>(&mut receiving).await
        };
        let answer = time::timeout(LOOKING, answer).await.ok().flatten();
        offered.extend(answer.ok_or(FetchError::NotThere)?);
    }
    Ok(offered)
}

/// Fetch `whole` into `file`, going on from what an earlier try left. `have`
/// is told how much is here. Dropped halfway, it's gone on with by the next.
///
/// # Errors
///
/// [`FetchError`]; what's here already is kept, but for [`FetchError::Damaged`].
pub async fn fetch(connection: &Connection, whole: Whole, file: &Path, mut have: impl FnMut(u64)) -> Result<(), FetchError> {
    if is_here(whole, file).await? {
        return Ok(());
    }
    let folder = file.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(folder)?;
    let part = folder.join(format!(".{}.part", whole.hash.hex()));
    let (mut hashing, mut here) = already(&part).await;
    if here > whole.size {
        fs::remove_file(&part)?;
        (hashing, here) = (Hashing::default(), 0);
    }
    have(here);
    if here < whole.size {
        let mut writing = OpenOptions::new().create(true).append(true).open(&part)?;
        let asked = async {
            let (mut sending, receiving) = connection.open_bi().await.ok()?;
            let ask = Ask::Send {
                hash: whole.hash,
                from: here,
            };
            wire::write(&mut sending, &ask).await.then_some(receiving)
        };
        let mut receiving = asked.await.ok_or(FetchError::NotThere)?;
        let mut bytes = vec![0; PIECE];
        while here < whole.size {
            let some = time::timeout(SILENCE, receiving.read(&mut bytes)).await;
            let Ok(Ok(Some(some))) = some else {
                return Err(FetchError::NotThere);
            };
            // More than it's long isn't it.
            let Some(more) = bytes.get(..some).filter(|more| here + more.len() as u64 <= whole.size) else {
                break;
            };
            writing.write_all(more)?;
            hashing.take(more);
            here += more.len() as u64;
            have(here);
        }
        writing.sync_all()?;
    }
    if here != whole.size || hashing.done() != whole.hash {
        fs::remove_file(&part)?;
        return Err(FetchError::Damaged);
    }
    // Written by somebody else meanwhile: theirs stays.
    if is_here(whole, file).await? {
        fs::remove_file(&part)?;
        return Ok(());
    }
    Ok(fs::rename(&part, file)?)
}

/// Whether `file` is `whole` already.
async fn is_here(whole: Whole, file: &Path) -> Result<bool, FetchError> {
    let Ok(there) = fs::metadata(file) else { return Ok(false) };
    let path = file.to_owned();
    let is_it = there.len() == whole.size
        && tokio::task::spawn_blocking(move || crate::home::hash_of(&path))
            .await
            .is_ok_and(|hash| hash.is_ok_and(|hash| hash == whole.hash));
    let name = || file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    if is_it { Ok(true) } else { Err(FetchError::NameTaken(name())) }
}

/// What `part` holds.
async fn already(part: &Path) -> (Hashing, u64) {
    let part = part.to_owned();
    let read = tokio::task::spawn_blocking(move || {
        let mut hashing = Hashing::default();
        read_into(&part, &mut hashing).map(|read| (hashing, read))
    });
    read.await.ok().and_then(Result::ok).unwrap_or_default()
}

/// Fetch what `wanted` has into `folder` from the machine at `home`, one after
/// the other, for as long as somebody holds the other end of `wanted`. When
/// the playhead goes where another recording is needed sooner, that one is
/// fetched at once and the first gone on with after it.
pub async fn keep(endpoint: Endpoint, home: EndpointAddr, folder: PathBuf, mut wanted: watch::Receiver<Wanted>, room: Room, tell: Tell) {
    let mut here = BTreeSet::new();
    let mut pause = AT_FIRST;
    loop {
        if let Ok(connection) = endpoint.connect(home.clone(), MEDIA).await {
            let before = here.len();
            let ended = on_a_line(&connection, &folder, &mut wanted, &mut here, (&room, &tell)).await;
            connection.close(DONE.into(), b"");
            if ended {
                return;
            }
            if here.len() > before {
                pause = AT_FIRST;
            }
        }
        let mut asking = wanted.clone();
        tokio::select! {
            () = time::sleep(pause) => pause = (pause * 2).min(AT_MOST),
            () = nobody_wants(&mut asking) => return,
        }
    }
}

async fn nobody_wants(wanted: &mut watch::Receiver<Wanted>) {
    while wanted.changed().await.is_ok() {}
}

/// True when nobody wants any more; false when the line broke.
async fn on_a_line(
    connection: &Connection,
    folder: &Path,
    wanted: &mut watch::Receiver<Wanted>,
    here: &mut BTreeSet<MediaId>,
    (room, tell): (&Room, &Tell),
) -> bool {
    let mut offered: BTreeMap<MediaId, Offered> = BTreeMap::new();
    // Not there, or failed: by what was taken then.
    let mut not: BTreeSet<(MediaId, bool)> = BTreeSet::new();
    loop {
        let now = wanted.borrow_and_update().clone();
        let small = now.takes == Takes::Small;
        let mut left = now.needed.clone();
        left.retain(|one| !here.contains(&one.media) && !not.contains(&(one.media.clone(), small)));
        let first = next(&left, &now.place).filter(|_| now.takes != Takes::Nothing).cloned();
        let Some(Needed { media, .. }) = first else {
            tokio::select! {
                changed = wanted.changed() => if changed.is_err() { return true },
                _ = connection.closed() => return false,
            }
            continue;
        };
        if !offered.contains_key(&media) {
            // The most urgent alone first, for home reads each one whole.
            match about(connection, std::slice::from_ref(&media)).await {
                Ok(said) => offered.extend(said.into_iter().map(|one| (one.media.clone(), one))),
                Err(_) => return false,
            }
        }
        let found = offered.get(&media).and_then(|offered| now.takes.of(offered));
        let Some((whole, file)) = found.zip(place_of(folder, &media, small)) else {
            not.insert((media.clone(), small));
            tell(Told::NotThere { media });
            continue;
        };
        let fetching = async {
            room(whole.size)?;
            let mut told = None;
            let have = |have: u64| {
                // A hundred times a file is enough to draw.
                let step = have / (whole.size / 100).max(1);
                if told.replace(step) != Some(step) {
                    let media = media.clone();
                    tell(Told::Fetching {
                        media,
                        have,
                        of: whole.size,
                    });
                }
            };
            fetch(connection, whole, &file, have).await
        };
        let fetched = tokio::select! {
            fetched = fetching => fetched,
            sooner = sooner_than(&media, wanted, here, &not) => {
                if sooner { continue } else { return true }
            }
        };
        match fetched {
            Ok(()) => {
                here.insert(media.clone());
                tell(Told::Here { media, file });
            }
            Err(FetchError::NotThere) if connection.close_reason().is_some() => return false,
            Err(FetchError::NotThere) => {
                // Home has another in its place, or lost it: asked anew once.
                if offered.remove(&media).is_none() {
                    not.insert((media, small));
                }
                time::sleep(AT_FIRST).await;
            }
            Err(why) => {
                tracing::warn!(%why, "a recording wasn't fetched");
                not.insert((media.clone(), small));
                tell(Told::Failed { media, why });
            }
        }
    }
}

/// Waits till another than `media` is to come first: true. False when nobody
/// wants any more.
async fn sooner_than(
    media: &MediaId,
    wanted: &mut watch::Receiver<Wanted>,
    here: &BTreeSet<MediaId>,
    not: &BTreeSet<(MediaId, bool)>,
) -> bool {
    loop {
        if wanted.changed().await.is_err() {
            return false;
        }
        let now = wanted.borrow_and_update();
        let small = now.takes == Takes::Small;
        let mut left = now.needed.clone();
        left.retain(|one| !here.contains(&one.media) && !not.contains(&(one.media.clone(), small)));
        if next(&left, &now.place).is_none_or(|first| first.media != *media) {
            return true;
        }
    }
}
