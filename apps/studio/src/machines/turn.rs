//! Whose turn it is on this computer to answer the others.
//!
//! They know the computer by one key, and the relay leads to whoever called
//! with it last: two programs at once would take each other's calls. So the
//! one that answers holds a lock on a file beside that key. It goes with its
//! process, however that ends, and the next one has it.
//!
//! The doorkeeper ([`super::doorkeeper`]) gives its turn up to a Session that
//! asks for it, on the socket the file names while it's the doorkeeper's.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io::{self, BufRead as _, BufReader, Read as _, Seek as _, Write as _},
    os::unix::{
        ffi::OsStrExt as _,
        net::{UnixListener, UnixStream},
    },
    path::{Path, PathBuf},
    sync::mpsc,
    time::{Duration, Instant},
};

use home_machine::desk::Open;
use serde::{Deserialize, Serialize};

/// Held for as long as this program answers.
pub(super) struct Turn(File);

/// What a Session says to the doorkeeper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Says {
    /// It answers from now on: with the song it was started for, if the
    /// doorkeeper started it.
    MyTurn(Option<Open>),
    /// The song it was started for didn't open.
    DidntOpen(String),
}

const LOCK: &str = "answers.lock";
/// How long the doorkeeper is given to answer what it was asked and to go.
const GOES_WITHIN: Duration = Duration::from_secs(10);
/// How long a program may take over a word it has begun to say.
const SAYS_WITHIN: Duration = Duration::from_secs(2);

fn file(folder: &Path) -> io::Result<File> {
    std::fs::create_dir_all(folder)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(folder.join(LOCK))
}

impl Turn {
    /// It's this program's turn for the computer whose key is in `folder`;
    /// none while it's another's.
    pub(super) fn take(folder: &Path) -> io::Result<Option<Turn>> {
        let file = file(folder)?;
        match file.try_lock() {
            Ok(()) => Turn(file).begun().map(Some),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(why)) => Err(why),
        }
    }

    /// Once it's nobody else's: this waits, for days if need be.
    pub(super) fn wait(folder: &Path) -> io::Result<Turn> {
        let file = file(folder)?;
        file.lock()?;
        Turn(file).begun()
    }

    /// The socket of whoever had it before isn't this one's.
    fn begun(self) -> io::Result<Turn> {
        self.0.set_len(0)?;
        Ok(self)
    }

    /// Whoever wants it may say so at `socket`.
    pub(super) fn is_asked_for_at(&mut self, socket: &Path) -> io::Result<()> {
        self.0.rewind()?;
        self.0.write_all(socket.as_os_str().as_bytes())?;
        self.0.flush()
    }

    /// From whoever has it now, who's told `says` if it's the doorkeeper;
    /// none when it's a Session's, which keeps it for as long as it runs.
    pub(super) fn ask_for(folder: &Path, says: &Says) -> io::Result<Option<Turn>> {
        if let Some(turn) = Turn::take(folder)? {
            return Ok(Some(turn));
        }
        // Until it's ours: the doorkeeper goes on once it sees this end.
        let Some(_asked) = say(folder, says)? else {
            return Ok(None);
        };
        let until = Instant::now() + SAYS_WITHIN;
        loop {
            match Turn::take(folder)? {
                None if Instant::now() < until => std::thread::sleep(Duration::from_millis(10)),
                turn => return Ok(turn),
            }
        }
    }
}

/// Tell the doorkeeper, if it has the turn, and wait until it has done what
/// that asks of it. The line to it, still open.
pub(super) fn say(folder: &Path, says: &Says) -> io::Result<Option<UnixStream>> {
    let mut named = Vec::new();
    file(folder)?.read_to_end(&mut named)?;
    if named.is_empty() {
        return Ok(None);
    }
    let socket = PathBuf::from(std::ffi::OsStr::from_bytes(&named));
    // It ended between the two: the next look finds its turn free.
    let Ok(mut line) = UnixStream::connect(socket) else {
        return Ok(None);
    };
    line.set_read_timeout(Some(GOES_WITHIN))?;
    let mut text = serde_json::to_vec(says)?;
    text.push(b'\n');
    line.write_all(&text)?;
    line.read_exact(&mut [0])?;
    Ok(Some(line))
}

/// What's said to the doorkeeper: whoever says it waits until this is
/// dropped or [`done`](Said::done).
pub(super) struct Said {
    pub(super) says: Says,
    line: UnixStream,
}

impl Said {
    /// Done, and wait until they've gone on: for a turn given up, until they
    /// have it.
    pub(super) fn done(mut self) {
        // One that has gone waits for nothing.
        _ = self.line.write_all(&[1]);
        _ = self.line.set_read_timeout(Some(GOES_WITHIN));
        _ = self.line.read(&mut [0]);
    }
}

/// Hear what's said at `socket`, a new one in a folder of this user's alone.
pub(super) fn listen(socket: &Path) -> io::Result<mpsc::Receiver<Said>> {
    match std::fs::remove_file(socket) {
        Err(why) if why.kind() != io::ErrorKind::NotFound => return Err(why),
        _ => {}
    }
    let listener = UnixListener::bind(socket)?;
    let (told, hears) = mpsc::channel();
    std::thread::Builder::new().name("whose turn".into()).spawn(move || {
        for line in listener.incoming() {
            let Ok(line) = line else { continue };
            // One at a time: each says a word and is quick about it.
            if let Some(said) = hear(line)
                && told.send(said).is_err()
            {
                return;
            }
        }
    })?;
    Ok(hears)
}

fn hear(line: UnixStream) -> Option<Said> {
    line.set_read_timeout(Some(SAYS_WITHIN)).ok()?;
    let mut text = String::new();
    BufReader::new(line.try_clone().ok()?.take(64 * 1024)).read_line(&mut text).ok()?;
    let says = serde_json::from_str(&text).ok()?;
    Some(Said { says, line })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> Open {
        Open {
            project: Some((7, "A song".into())),
            holds: (2, 5),
            opening: None,
        }
    }

    #[test]
    fn it_is_one_programs_at_a_time_and_the_next_ones_once_that_ends() {
        let folder = tempfile::tempdir().unwrap();
        let mine = Turn::take(folder.path()).unwrap().expect("nobody has it");
        assert!(Turn::take(folder.path()).unwrap().is_none());
        let session = Says::MyTurn(None);
        assert!(
            Turn::ask_for(folder.path(), &session).unwrap().is_none(),
            "a Session gives it up to nobody"
        );
        let at = folder.path().to_path_buf();
        let waits = std::thread::spawn(move || Turn::wait(&at).map(drop));
        drop(mine);
        waits.join().unwrap().unwrap();
        assert!(Turn::take(folder.path()).unwrap().is_some());
    }

    #[test]
    fn the_doorkeeper_gives_it_up_to_a_session_that_asks_and_waits_until_it_has_it() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("asked.sock");
        let mut mine = Turn::take(folder.path()).unwrap().expect("nobody has it");
        let hears = listen(&socket).unwrap();
        mine.is_asked_for_at(&socket).unwrap();

        let at = folder.path().to_path_buf();
        let session = std::thread::spawn(move || Turn::ask_for(&at, &Says::MyTurn(Some(open()))).unwrap());
        let said = hears.recv_timeout(Duration::from_secs(10)).expect("it asks");
        assert_eq!(said.says, Says::MyTurn(Some(open())));
        assert!(Turn::take(folder.path()).unwrap().is_none(), "not before the doorkeeper has gone");
        drop(mine);
        said.done();
        assert!(Turn::take(folder.path()).unwrap().is_none(), "it's the Session's");
        let turn = session.join().unwrap().expect("it has it");
        // Whose socket it was isn't there to be asked at any more.
        assert_eq!(std::fs::read(folder.path().join(LOCK)).unwrap(), b"");
        drop(turn);
    }

    #[test]
    fn a_song_that_didnt_open_is_told_and_the_doorkeeper_stays() {
        let folder = tempfile::tempdir().unwrap();
        let didnt = Says::DidntOpen("the drive isn't there".into());
        assert!(say(folder.path(), &didnt).unwrap().is_none(), "nobody to tell");
        let socket = folder.path().join("asked.sock");
        let mut mine = Turn::take(folder.path()).unwrap().expect("nobody has it");
        let hears = listen(&socket).unwrap();
        mine.is_asked_for_at(&socket).unwrap();
        let at = folder.path().to_path_buf();
        let told = std::thread::spawn({
            let didnt = didnt.clone();
            move || say(&at, &didnt).unwrap().is_some()
        });
        let said = hears.recv_timeout(Duration::from_secs(10)).expect("it's told");
        assert_eq!(said.says, didnt);
        // `done` waits for them to go on.
        std::thread::spawn(move || said.done());
        assert!(told.join().unwrap());
        assert!(Turn::take(folder.path()).unwrap().is_none());
    }

    #[test]
    fn whoever_says_something_else_or_nothing_is_passed_over() {
        let folder = tempfile::tempdir().unwrap();
        let socket = folder.path().join("asked.sock");
        let hears = listen(&socket).unwrap();
        for words in ["", "what?\n", "{\"my_turn\":"] {
            let mut line = UnixStream::connect(&socket).unwrap();
            line.write_all(words.as_bytes()).unwrap();
        }
        let mut line = UnixStream::connect(&socket).unwrap();
        line.write_all(b"{\"my_turn\":null}\n").unwrap();
        let said = hears.recv_timeout(Duration::from_secs(10)).expect("the one that says it");
        assert_eq!(said.says, Says::MyTurn(None));
        assert!(hears.try_recv().is_err());
    }
}
